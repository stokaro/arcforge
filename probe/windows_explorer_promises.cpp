// Exercise the real Explorer virtual-file receiver on a hosted desktop.
#define UNICODE
#define _UNICODE
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#include <objidl.h>
#include <ole2.h>
#include <shellapi.h>
#include <shldisp.h>
#include <shlobj.h>

#include <algorithm>
#include <array>
#include <atomic>
#include <chrono>
#include <cstddef>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <iostream>
#include <iterator>
#include <stdexcept>
#include <string>
#include <string_view>
#include <thread>
#include <utility>
#include <vector>

namespace fs = std::filesystem;
using namespace std::chrono_literals;

struct Entry {
    const wchar_t* name;
    bool directory;
    std::string_view contents;
};
constexpr std::array entries{
    Entry{L"Guide.txt", false, "guide bytes\n"},
    Entry{L"Bundle Notes", true, {}},
    Entry{L"Bundle Notes\\Note.txt", false, "notes bytes\n"},
    Entry{L"Bundle Notes\\Empty", true, {}},
};

struct Formats {
    CLIPFORMAT descriptors;
    CLIPFORMAT contents;
    CLIPFORMAT in_drag;
    CLIPFORMAT performed;
    CLIPFORMAT logical;
    CLIPFORMAT pasted;
} formats{};

enum class Phase { Held, Released, Canceled };
struct Observation {
    std::atomic<Phase> phase{Phase::Held};
    std::atomic<bool> began{false};
    std::atomic<bool> ended{false};
    std::atomic<bool> copy_feedback{false};
    std::atomic<bool> in_operation{false};
    std::atomic<bool> rendering{false};
    std::atomic<unsigned> early_requests{0};
    std::atomic<unsigned> late_requests{0};
    std::atomic<unsigned> files_served{0};
    std::atomic<bool> paths_served{false};
    std::atomic<bool> contents_served{false};
    std::atomic<HRESULT> result{E_PENDING};
    std::atomic<DWORD> effect{DROPEFFECT_NONE};
};
std::array<Observation, 3> observations;
std::atomic<unsigned> trial_index{0};
bool physical_files = false;
bool hybrid_offer = false;
bool worker_rendering = false;
fs::path scratch;
constexpr std::string_view zone = "[ZoneTransfer]\r\nZoneId=3\r\n";

fs::path zone_stream(const fs::path& path) {
    return path.wstring() + L":Zone.Identifier";
}

fs::path staged_selection(unsigned index) {
    return scratch / (L"source-" + std::to_wstring(index + 1));
}

void require(bool condition, const char* message) {
    if (!condition) throw std::runtime_error(message);
}

HRESULT global_data(const void* data, size_t size, STGMEDIUM* medium) {
    HGLOBAL memory = GlobalAlloc(GMEM_MOVEABLE, size);
    if (!memory) return E_OUTOFMEMORY;
    void* buffer = GlobalLock(memory);
    if (!buffer) {
        GlobalFree(memory);
        return E_OUTOFMEMORY;
    }
    std::memcpy(buffer, data, size);
    GlobalUnlock(memory);
    medium->tymed = TYMED_HGLOBAL;
    medium->hGlobal = memory;
    return S_OK;
}

class FileOffer final : public IDataObject, public IDataObjectAsyncCapability {
    std::atomic<ULONG> references{1};
    Observation& observed;
    fs::path staged;
    bool prepared = false;
    BOOL async = FALSE;

    void write_paths() {
        require(fs::create_directory(staged), "The source fixture already exists");
        for (const Entry& entry : entries) {
            const auto path = staged / entry.name;
            if (entry.directory) {
                require(fs::create_directory(path), "Could not make a private fixture folder");
                continue;
            }
            std::ofstream payload(path, std::ios::binary);
            payload << entry.contents;
            payload.close();
            require(payload.good(), "Could not write a private fixture file");
            std::ofstream marker(zone_stream(path), std::ios::binary);
            marker << zone;
            marker.close();
            require(marker.good(), "Could not write the fixture Zone.Identifier");
        }
    }

    bool render_paths() {
        if (!worker_rendering) {
            write_paths();
            return true;
        }
        HANDLE finished = CreateEventW(nullptr, TRUE, FALSE, nullptr);
        require(finished != nullptr, "Could not make a render completion event");
        bool succeeded = false;
        std::thread render;
        try {
            render = std::thread([&] {
                observed.rendering = true;
                try {
                    // Keep the worker active long enough to check window dispatch.
                    std::this_thread::sleep_for(850ms);
                    write_paths();
                    succeeded = true;
                } catch (const std::exception& failure) {
                    std::cerr << failure.what() << std::endl;
                }
                observed.rendering = false;
                SetEvent(finished);
            });
        } catch (...) {
            CloseHandle(finished);
            throw;
        }
        DWORD waited = WAIT_FAILED;
        do {
            waited = MsgWaitForMultipleObjectsEx(1, &finished, INFINITE, QS_PAINT | QS_SENDMESSAGE, 0);
            if (waited == WAIT_OBJECT_0 + 1) {
                // Peek dispatches synchronous window messages. Also allow paints,
                // without feeding new key and mouse events into the active drop.
                MSG message{};
                while (PeekMessageW(&message, nullptr, WM_PAINT, WM_PAINT, PM_REMOVE)) {
                    DispatchMessageW(&message);
                }
            }
        } while (waited == WAIT_OBJECT_0 + 1);
        render.join();
        CloseHandle(finished);
        require(waited == WAIT_OBJECT_0, "The OLE apartment did not dispatch the worker wait");
        return succeeded;
    }

    bool preparing = false;
    HRESULT physical_paths(STGMEDIUM* medium) {
        try {
            if (preparing) return E_PENDING;
            if (!prepared) {
                preparing = true;
                prepared = render_paths();
                preparing = false;
                if (!prepared) return E_FAIL;
            }
            std::vector<wchar_t> paths;
            for (const size_t index : {size_t{0}, size_t{1}}) {
                const auto name = (staged / entries[index].name).wstring();
                paths.insert(paths.end(), name.begin(), name.end());
                paths.push_back(L'\0');
            }
            paths.push_back(L'\0');
            DROPFILES header{};
            header.pFiles = sizeof(header);
            header.fWide = TRUE;
            const size_t path_bytes = paths.size() * sizeof(wchar_t);
            std::vector<std::byte> data(sizeof(header) + path_bytes);
            std::memcpy(data.data(), &header, sizeof(header));
            std::memcpy(data.data() + sizeof(header), paths.data(), path_bytes);
            observed.files_served = (1u << 0) | (1u << 2);
            const HRESULT result = global_data(data.data(), data.size(), medium);
            if (SUCCEEDED(result)) observed.paths_served = true;
            return result;
        } catch (const std::exception& failure) {
            std::cerr << failure.what() << std::endl;
            return E_FAIL;
        }
    }

public:
    FileOffer(Observation& observation, fs::path stage) : observed(observation), staged(std::move(stage)) {}

    IFACEMETHODIMP QueryInterface(REFIID id, void** result) override {
        if (!result) return E_POINTER;
        *result = nullptr;
        if (id == __uuidof(IUnknown) || id == __uuidof(IDataObject))
            *result = static_cast<IDataObject*>(this);
        else if (id == __uuidof(IDataObjectAsyncCapability))
            *result = static_cast<IDataObjectAsyncCapability*>(this);
        else
            return E_NOINTERFACE;
        AddRef();
        return S_OK;
    }
    IFACEMETHODIMP_(ULONG) AddRef() override { return ++references; }
    IFACEMETHODIMP_(ULONG) Release() override {
        const ULONG left = --references;
        if (left == 0) delete this;
        return left;
    }
    IFACEMETHODIMP QueryGetData(FORMATETC* format) override {
        if (!format) return E_POINTER;
        if (format->dwAspect != DVASPECT_CONTENT) return DV_E_DVASPECT;
        if (format->cfFormat == formats.in_drag || ((physical_files || hybrid_offer) && format->cfFormat == CF_HDROP) ||
            (!physical_files && format->cfFormat == formats.descriptors))
            return format->tymed & TYMED_HGLOBAL ? S_OK : DV_E_TYMED;
        if (physical_files || format->cfFormat != formats.contents) return DV_E_FORMATETC;
        if (!(format->tymed & TYMED_ISTREAM)) return DV_E_TYMED;
        // -1 is the non-indexed format returned by EnumFormatEtc.
        if (format->lindex == -1) return S_OK;
        if (format->lindex < 0 || static_cast<size_t>(format->lindex) >= entries.size())
            return DV_E_LINDEX;
        return S_OK;
    }
    IFACEMETHODIMP GetData(FORMATETC* format, STGMEDIUM* medium) override {
        if (!medium) return E_POINTER;
        *medium = {};
        const HRESULT query = QueryGetData(format);
        if (FAILED(query)) return query;
        if (format->cfFormat == formats.descriptors) {
            struct Group {
                UINT count;
                FILEDESCRIPTORW files[entries.size()];
            } group{};
            static_assert(offsetof(Group, files) == offsetof(FILEGROUPDESCRIPTORW, fgd));
            group.count = static_cast<UINT>(entries.size());
            for (size_t i = 0; i < entries.size(); ++i) {
                FILEDESCRIPTORW& descriptor = group.files[i];
                const Entry& entry = entries[i];
                descriptor.dwFlags = FD_ATTRIBUTES | static_cast<DWORD>(FD_UNICODE);
                descriptor.dwFileAttributes = entry.directory ? FILE_ATTRIBUTE_DIRECTORY : FILE_ATTRIBUTE_NORMAL;
                if (!entry.directory) {
                    descriptor.dwFlags |= FD_FILESIZE;
                    descriptor.nFileSizeLow = static_cast<DWORD>(entry.contents.size());
                }
                wcscpy_s(descriptor.cFileName, entry.name);
            }
            return global_data(&group, sizeof(group), medium);
        }
        if (format->cfFormat == formats.in_drag) {
            const DWORD value = observed.phase == Phase::Held ? 1 : 0;
            return global_data(&value, sizeof(value), medium);
        }
        const Phase phase = observed.phase.load();
        const bool paths = format->cfFormat == CF_HDROP;
        std::cout << (paths ? "path-request" : "content-request") << " index=" << format->lindex
                  << " phase=" << (phase == Phase::Held ? "held" : phase == Phase::Released ? "released" : "canceled")
                  << std::endl;
        if (phase != Phase::Released) {
            ++observed.early_requests;
            return E_PENDING;
        }
        ++observed.late_requests;
        if (paths) return physical_paths(medium);
        if (format->lindex < 0) return DV_E_LINDEX;
        const auto& entry = entries[static_cast<size_t>(format->lindex)];
        IStream* stream = nullptr;
        HRESULT state = CreateStreamOnHGlobal(nullptr, TRUE, &stream);
        if (FAILED(state)) return state;
        if (!entry.contents.empty()) {
            state = stream->Write(entry.contents.data(), static_cast<ULONG>(entry.contents.size()), nullptr);
            if (SUCCEEDED(state)) state = stream->Seek(LARGE_INTEGER{}, STREAM_SEEK_SET, nullptr);
        }
        if (FAILED(state)) {
            stream->Release();
            return state;
        }
        medium->tymed = TYMED_ISTREAM;
        medium->pstm = stream;
        if (!entry.directory) {
            observed.files_served.fetch_or(1u << static_cast<unsigned>(format->lindex));
            observed.contents_served = true;
        }
        return S_OK;
    }
    IFACEMETHODIMP EnumFormatEtc(DWORD direction, IEnumFORMATETC** enumerator) override {
        if (direction != DATADIR_GET) return E_NOTIMPL;
        if (physical_files) {
            const FORMATETC offered[] = {
                {CF_HDROP, nullptr, DVASPECT_CONTENT, -1, TYMED_HGLOBAL},
                {formats.in_drag, nullptr, DVASPECT_CONTENT, -1, TYMED_HGLOBAL},
            };
            return SHCreateStdEnumFmtEtc(ARRAYSIZE(offered), offered, enumerator);
        }
        const FORMATETC offered[] = {
            {formats.descriptors, nullptr, DVASPECT_CONTENT, -1, TYMED_HGLOBAL},
            {formats.contents, nullptr, DVASPECT_CONTENT, -1, TYMED_ISTREAM},
            {formats.in_drag, nullptr, DVASPECT_CONTENT, -1, TYMED_HGLOBAL},
            {CF_HDROP, nullptr, DVASPECT_CONTENT, -1, TYMED_HGLOBAL},
        };
        const UINT count = hybrid_offer ? 4u : 3u;
        return SHCreateStdEnumFmtEtc(count, offered, enumerator);
    }
    IFACEMETHODIMP SetData(FORMATETC* format, STGMEDIUM* medium, BOOL release) override {
        if (!format || !medium) return E_POINTER;
        if (format->cfFormat != formats.performed && format->cfFormat != formats.logical &&
            format->cfFormat != formats.pasted) return DV_E_FORMATETC;
        if (release) ReleaseStgMedium(medium);
        return S_OK;
    }
    IFACEMETHODIMP GetDataHere(FORMATETC*, STGMEDIUM*) override { return E_NOTIMPL; }
    IFACEMETHODIMP GetCanonicalFormatEtc(FORMATETC*, FORMATETC* output) override {
        if (output) output->ptd = nullptr;
        return E_NOTIMPL;
    }
    IFACEMETHODIMP DAdvise(FORMATETC*, DWORD, IAdviseSink*, DWORD*) override { return OLE_E_ADVISENOTSUPPORTED; }
    IFACEMETHODIMP DUnadvise(DWORD) override { return OLE_E_ADVISENOTSUPPORTED; }
    IFACEMETHODIMP EnumDAdvise(IEnumSTATDATA**) override { return OLE_E_ADVISENOTSUPPORTED; }
    IFACEMETHODIMP SetAsyncMode(BOOL enabled) override { async = enabled; return S_OK; }
    IFACEMETHODIMP GetAsyncMode(BOOL* enabled) override {
        if (!enabled) return E_POINTER;
        *enabled = async;
        return S_OK;
    }
    IFACEMETHODIMP StartOperation(IBindCtx*) override {
        observed.in_operation = true;
        std::cout << "async-start" << std::endl;
        return S_OK;
    }
    IFACEMETHODIMP InOperation(BOOL* active) override {
        if (!active) return E_POINTER;
        *active = observed.in_operation.load();
        return S_OK;
    }
    IFACEMETHODIMP EndOperation(HRESULT result, IBindCtx*, DWORD effect) override {
        observed.in_operation = false;
        std::cout << "async-end result=" << std::hex << result << std::dec << " effect=" << effect << std::endl;
        return S_OK;
    }
};

class DragSource final : public IDropSource {
    std::atomic<ULONG> references{1};
    Observation& observed;
public:
    explicit DragSource(Observation& observation) : observed(observation) {}
    IFACEMETHODIMP QueryInterface(REFIID id, void** result) override {
        if (!result) return E_POINTER;
        *result = nullptr;
        if (id != __uuidof(IUnknown) && id != __uuidof(IDropSource)) return E_NOINTERFACE;
        *result = static_cast<IDropSource*>(this);
        AddRef();
        return S_OK;
    }
    IFACEMETHODIMP_(ULONG) AddRef() override { return ++references; }
    IFACEMETHODIMP_(ULONG) Release() override {
        const ULONG left = --references;
        if (left == 0) delete this;
        return left;
    }
    IFACEMETHODIMP QueryContinueDrag(BOOL escape, DWORD keys) override {
        if (escape) {
            std::cout << "OLE delivered Escape" << std::endl;
            observed.phase = Phase::Canceled;
            return DRAGDROP_S_CANCEL;
        }
        if (!(keys & MK_LBUTTON)) {
            observed.phase = Phase::Released;
            return DRAGDROP_S_DROP;
        }
        return S_OK;
    }
    IFACEMETHODIMP GiveFeedback(DWORD effect) override {
        if (effect & DROPEFFECT_COPY) observed.copy_feedback = true;
        return DRAGDROP_S_USEDEFAULTCURSORS;
    }
};

void perform_drop(unsigned index) {
    auto& current = observations.at(index);
    auto* data = new FileOffer(current, staged_selection(index));
    auto* drag = new DragSource(current);
    data->SetAsyncMode(physical_files ? FALSE : TRUE);
    DWORD effect = DROPEFFECT_NONE;
    current.began = true;
    current.result = DoDragDrop(data, drag, DROPEFFECT_COPY, &effect);
    current.effect = effect;
    data->Release();
    drag->Release();
    current.ended = true;
}

LRESULT CALLBACK source_window(HWND window, UINT message, WPARAM wparam, LPARAM lparam) {
    if (message == WM_LBUTTONDOWN) {
        const unsigned index = trial_index.load();
        perform_drop(index);
        return 0;
    }
    if (message == WM_APP + 1) return 713;
    if (message == WM_DESTROY) {
        PostQuitMessage(0);
        return 0;
    }
    return DefWindowProcW(window, message, wparam, lparam);
}

struct SearchWindow { std::wstring name; HWND match = nullptr; };
BOOL CALLBACK find_explorer_window(HWND window, LPARAM data) {
    auto& search = *reinterpret_cast<SearchWindow*>(data);
    wchar_t kind[64]{};
    wchar_t title[1024]{};
    if (IsWindowVisible(window) && GetClassNameW(window, kind, ARRAYSIZE(kind)) &&
        std::wstring_view(kind) == L"CabinetWClass" && GetWindowTextW(window, title, ARRAYSIZE(title)) &&
        std::wstring_view(title).find(search.name) != std::wstring_view::npos) {
        search.match = window;
        return FALSE;
    }
    return TRUE;
}

template <typename Condition> void wait_for(Condition condition, const char* message) {
    const auto deadline = std::chrono::steady_clock::now() + 20s;
    while (std::chrono::steady_clock::now() < deadline) {
        if (condition()) return;
        std::this_thread::sleep_for(60ms);
    }
    throw std::runtime_error(message);
}

void button(DWORD flags) {
    INPUT event{};
    event.type = INPUT_MOUSE;
    event.mi.dwFlags = flags;
    require(SendInput(1, &event, sizeof(event)) == 1, "SendInput did not deliver the button event");
}

void escape_key() {
    // A real keypress stays down long enough for a separate event turn.
    INPUT event{};
    event.type = INPUT_KEYBOARD;
    event.ki.wVk = VK_ESCAPE;
    require(SendInput(1, &event, sizeof(INPUT)) == 1, "SendInput did not press Escape");
    std::this_thread::sleep_for(180ms);
    event.ki.dwFlags = KEYEVENTF_KEYUP;
    require(SendInput(1, &event, sizeof(INPUT)) == 1, "SendInput did not release Escape");
}

bool owns_point(HWND window, POINT point) {
    return GetAncestor(WindowFromPoint(point), GA_ROOT) == window;
}

void verify_file(const fs::path& path, std::string_view expected) {
    std::ifstream input(path, std::ios::binary);
    const std::string actual((std::istreambuf_iterator<char>(input)), std::istreambuf_iterator<char>{});
    require(input.is_open() && actual == expected, "Explorer wrote incorrect fixture bytes");
}

constexpr std::string_view previous_notes = "the original destination notes\n";

bool has_fixture_bytes(const fs::path& path, std::string_view expected) {
    std::ifstream input(path, std::ios::binary);
    return input.is_open() &&
           std::string(std::istreambuf_iterator<char>(input), {}) == expected;
}

void observe_nested_conflict(const fs::path& target) {
    const auto nested = target / L"Bundle Notes" / L"Note.txt";
    bool accepted_folder = false;
    bool file_question = false;
    const auto deadline = std::chrono::steady_clock::now() + 14s;
    while (std::chrono::steady_clock::now() < deadline) {
        const HWND folder = FindWindowW(nullptr, L"Confirm Folder Replace");
        if (folder && !accepted_folder) {
            require(has_fixture_bytes(nested, previous_notes), "Fixture changed before the folder question");
            const HWND yes = GetDlgItem(folder, IDYES);
            require(yes && PostMessageW(folder, WM_COMMAND, IDYES, reinterpret_cast<LPARAM>(yes)),
                    "Could not accept the folder merge");
            accepted_folder = true;
            std::cout << "accepted Explorer's folder merge" << std::endl;
        }
        for (const wchar_t* title : {L"Confirm File Replace", L"Replace or Skip Files", L"Copy File"}) {
            const HWND dialog = FindWindowW(nullptr, title);
            if (dialog && IsWindowVisible(dialog)) {
                std::wcout << L"Explorer showed this file question: " << title << std::endl;
                file_question = true;
                PostMessageW(dialog, WM_CLOSE, 0, 0);
                break;
            }
        }
        if (has_fixture_bytes(nested, entries[2].contents)) {
            std::cout << "nested file after accepting folder merge: replacement; separate file question="
                      << file_question << std::endl;
            require(accepted_folder && !file_question, "Unexpected conflict observation");
            return;
        }
        if (file_question) {
            std::this_thread::sleep_for(500ms);
            verify_file(nested, previous_notes);
            std::cout << "nested file after canceling the separate file question: original" << std::endl;
            return;
        }
        std::this_thread::sleep_for(100ms);
    }
    verify_file(nested, previous_notes);
    std::cout << "nested file at end of observation: original; accepted folder merge="
              << accepted_folder << std::endl;
}

HWND open_explorer(const fs::path& target) {
    require(fs::create_directory(target), "The drop directory already exists");
    const std::wstring arguments = L"/n,\"" + target.wstring() + L"\"";
    require(reinterpret_cast<INT_PTR>(ShellExecuteW(nullptr, L"open", L"explorer.exe", arguments.c_str(), nullptr, SW_SHOWNORMAL)) > 32,
            "Explorer did not open the fixture destination");
    SearchWindow search{target.filename().wstring()};
    wait_for([&] { EnumWindows(find_explorer_window, reinterpret_cast<LPARAM>(&search)); return search.match != nullptr; },
             "The Explorer destination window did not appear");
    return search.match;
}

void replay(HWND source, HWND explorer, const fs::path& target, const fs::path& output, unsigned index) {
    const bool cancel = index == 1;
    const bool conflict = index == 2 && hybrid_offer;
    const auto existing = target / L"Bundle Notes" / L"Note.txt";
    if (conflict) {
        fs::create_directory(existing.parent_path());
        std::ofstream output_file(existing, std::ios::binary);
        output_file << previous_notes;
        require(output_file.good(), "Could not write the existing fixture file");
    }
    const auto result_path = output / (L"Promised Entries " + std::to_wstring(index + 1));
    require(fs::create_directory(result_path), "The output directory already exists");
    const int width = GetSystemMetrics(SM_CXSCREEN);
    const int height = GetSystemMetrics(SM_CYSCREEN);
    require(width >= 760 && height >= 550, "The hosted display is too small for a real drag");
    ShowWindow(explorer, SW_RESTORE);
    require(SetWindowPos(explorer, HWND_TOP, width / 3, 64, width * 2 / 3 - 25, height - 155,
                         SWP_SHOWWINDOW) != FALSE,
            "Explorer could not be positioned on the desktop");
    RECT rect{};
    RECT source_rect{};
    POINT start{};
    POINT destination{};
    const auto describe_hit = [](const char* label, HWND window, POINT point, const RECT& bounds) {
        const HWND hit = WindowFromPoint(point);
        const HWND owner = GetAncestor(hit, GA_ROOT);
        wchar_t kind[128]{};
        wchar_t title[128]{};
        GetClassNameW(owner, kind, ARRAYSIZE(kind));
        GetWindowTextW(owner, title, ARRAYSIZE(title));
        std::wcout << label << L" window=" << window << L" point=" << point.x << L"," << point.y
                   << L" bounds=" << bounds.left << L"," << bounds.top << L"-" << bounds.right << L"," << bounds.bottom
                   << L" hit=" << hit << L" root=" << owner << L" class=" << kind << L" title=" << title << std::endl;
    };
    const auto find_destination = [&] {
        // Favor the right side of the file area, outside the centered Start menu.
        for (const int vertical : {2, 3}) {
            for (const int horizontal : {9, 8, 7}) {
                destination = {rect.left + (rect.right - rect.left) * horizontal / 10,
                               rect.top + (rect.bottom - rect.top) * vertical / 5};
                if (owns_point(explorer, destination)) return true;
            }
        }
        return false;
    };
    HWND dismissed_intro = nullptr;
    try {
        wait_for([&] {
            if (!GetWindowRect(explorer, &rect) || !GetClientRect(source, &source_rect)) return false;
            start = {source_rect.right / 2, source_rect.bottom / 2};
            if (!ClientToScreen(source, &start)) return false;
            if (!owns_point(source, start)) {
                const HWND covering = GetAncestor(WindowFromPoint(start), GA_ROOT);
                wchar_t kind[80]{};
                wchar_t title[128]{};
                if (covering && covering != dismissed_intro &&
                    GetClassNameW(covering, kind, ARRAYSIZE(kind)) &&
                    GetWindowTextW(covering, title, ARRAYSIZE(title)) &&
                    std::wstring_view(kind) == L"Windows.UI.Core.CoreWindow" &&
                    std::wstring_view(title) == L"Microsoft account") {
                    std::cout << "Closing the hosted Explorer first-run account prompt" << std::endl;
                    PostMessageW(covering, WM_CLOSE, 0, 0);
                    dismissed_intro = covering;
                }
                return false;
            }
            return find_destination();
        }, "The source and Explorer destination were not both visible");
    } catch (...) {
        GetWindowRect(source, &source_rect);
        GetWindowRect(explorer, &rect);
        describe_hit("source", source, start, source_rect);
        describe_hit("destination", explorer, destination, rect);
        throw;
    }
    trial_index = index;
    auto& observed = observations.at(index);
    require(SetCursorPos(start.x, start.y) != FALSE, "Could not reach the drag origin");
    button(MOUSEEVENTF_LEFTDOWN);
    try {
        wait_for([&] { return observed.began.load(); }, "The source did not begin an OLE drag");
        for (int step = 1; step <= 14; ++step) {
            SetCursorPos(start.x + (destination.x - start.x) * step / 14,
                         start.y + (destination.y - start.y) * step / 14);
            std::this_thread::sleep_for(60ms);
        }
        require(owns_point(explorer, destination), "The final drag point is outside Explorer");
        wait_for([&] { return observed.copy_feedback.load(); }, "Explorer did not advertise Copy");
        // Keep the offer visible for an extra dwell to observe eager requests.
        std::this_thread::sleep_for(750ms);
        if (!owns_point(explorer, destination)) {
            describe_hit("drop point after dwell", explorer, destination, rect);
            require(find_destination(), "The Explorer file area was covered during the held drag");
            // Recover at another visible part of the same Explorer window.
            // Never release over the overlay or credit Copy feedback from it.
            observed.copy_feedback = false;
            require(SetCursorPos(destination.x, destination.y) != FALSE, "Could not reach the exposed Explorer area");
            wait_for([&] { return observed.copy_feedback.load() && owns_point(explorer, destination); },
                     "Explorer did not regain the held Copy offer");
        }
        if (conflict) {
            verify_file(existing, previous_notes);
            require(!fs::exists(target / L"Guide.txt"), "Explorer wrote the new file before release");
        } else {
            require(fs::is_empty(target), "Explorer created output before release");
        }
        require(!fs::exists(staged_selection(index)), "The source materialized files before release");
        if (cancel) {
            std::cout << "sending Escape with source in foreground="
                      << (GetForegroundWindow() == source) << std::endl;
            escape_key();
            wait_for([&] { return observed.ended.load(); }, "Escape did not end the drag");
        }
    } catch (...) {
        try { escape_key(); button(MOUSEEVENTF_LEFTUP); } catch (...) {}
        throw;
    }
    button(MOUSEEVENTF_LEFTUP);
    if (conflict) {
        observe_nested_conflict(target);
        return;
    }
    if (worker_rendering && !hybrid_offer && !cancel) {
        wait_for([&] { return observed.rendering.load(); }, "Explorer did not start deferred rendering");
        DWORD_PTR response = 0;
        require(SendMessageTimeoutW(source, WM_APP + 1, 0, 0, SMTO_ABORTIFHUNG, 300, &response) != 0 &&
                    response == 713 && observed.rendering.load(),
                "The source window did not respond while the worker staged the files");
        std::cout << "verified source window responsive while rendering trial " << index + 1 << std::endl;
    }
    wait_for([&] { return observed.ended.load(); }, "OLE did not return from DoDragDrop");
    std::cout << "returned trial=" << index + 1 << " result=" << std::hex << observed.result.load() << std::dec
              << " effect=" << observed.effect.load() << " phase=" << static_cast<int>(observed.phase.load()) << std::endl;
    if (cancel) {
        require(observed.result == DRAGDROP_S_CANCEL && observed.effect == DROPEFFECT_NONE &&
                observed.files_served == 0 && fs::is_empty(target) && !fs::exists(staged_selection(index)),
                "Canceled drag rendered file contents or left output");
    } else {
        require(observed.result == DRAGDROP_S_DROP && observed.effect == DROPEFFECT_COPY,
                "Explorer did not accept the Copy drop");
        wait_for([&] { return fs::is_regular_file(target / L"Guide.txt") &&
                              fs::is_regular_file(target / L"Bundle Notes" / L"Note.txt") &&
                              fs::is_directory(target / L"Bundle Notes" / L"Empty"); },
                 "Explorer did not publish the file and nested folder");
        verify_file(target / L"Guide.txt", entries[0].contents);
        verify_file(target / L"Bundle Notes" / L"Note.txt", entries[2].contents);
        const bool guide_marked = std::ifstream(zone_stream(target / L"Guide.txt")).is_open();
        const bool notes_marked = std::ifstream(zone_stream(target / L"Bundle Notes" / L"Note.txt")).is_open();
        std::cout << "destination download marks: guide=" << guide_marked << " notes=" << notes_marked << std::endl;
        if (physical_files || guide_marked) verify_file(zone_stream(target / L"Guide.txt"), zone);
        if (physical_files || notes_marked) verify_file(zone_stream(target / L"Bundle Notes" / L"Note.txt"), zone);
        require(fs::is_empty(target / L"Bundle Notes" / L"Empty"), "The promised empty folder is not empty");
        require(std::distance(fs::directory_iterator(target), fs::directory_iterator()) == 2,
                "Explorer published an unexpected top-level item");
        require(observed.files_served == ((1u << 0) | (1u << 2)), "Explorer did not read both payloads");
        std::cout << "rendered transports: paths=" << observed.paths_served.load()
                  << " contents=" << observed.contents_served.load() << std::endl;
        if (observed.contents_served)
            wait_for([&] { return !observed.in_operation.load(); }, "Explorer did not finish the asynchronous virtual copy");
        fs::rename(target / L"Guide.txt", result_path / L"Guide.txt");
        fs::rename(target / L"Bundle Notes", result_path / L"Bundle Notes");
    }
    std::cout << "verified trial=" << index + 1 << " outcome=" << (cancel ? "canceled" : "copied")
              << " pre-release-or-canceled-requests=" << observed.early_requests
              << " released-requests=" << observed.late_requests << std::endl;
}

int wmain(int argc, wchar_t** argv) {
    try {
        require(argc == 4, "Pass an empty evidence directory, transport, and render mode");
        const std::wstring_view transport = argv[2];
        require(transport == L"virtual" || transport == L"paths" || transport == L"hybrid",
                "Choose virtual, paths, or hybrid");
        physical_files = transport == L"paths";
        hybrid_offer = transport == L"hybrid";
        const std::wstring_view rendering = argv[3];
        require(rendering == L"inline" || rendering == L"worker", "Choose inline or worker");
        worker_rendering = rendering == L"worker";
        wchar_t hosted[40]{};
        wchar_t actions[16]{};
        require(GetEnvironmentVariableW(L"RUNNER_ENVIRONMENT", hosted, ARRAYSIZE(hosted)) > 0 &&
                std::wstring_view(hosted) == L"github-hosted" &&
                GetEnvironmentVariableW(L"GITHUB_ACTIONS", actions, ARRAYSIZE(actions)) > 0 &&
                std::wstring_view(actions) == L"true", "This probe requires an isolated hosted desktop");
        const fs::path output = argv[1];
        require(fs::is_directory(output) && fs::is_empty(output), "Use a new empty evidence directory");
        scratch = output / L"source";
        require(fs::create_directory(scratch), "Could not make the source root");
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        require(SUCCEEDED(OleInitialize(nullptr)), "Could not initialize OLE in the source apartment");
        const auto clipboard_format = [](const wchar_t* name) {
            const UINT value = RegisterClipboardFormatW(name);
            require(value > 0 && value <= 0xffff, "Could not register an Explorer clipboard format");
            return static_cast<CLIPFORMAT>(value);
        };
        formats = {clipboard_format(CFSTR_FILEDESCRIPTORW), clipboard_format(CFSTR_FILECONTENTS),
                   clipboard_format(CFSTR_INDRAGLOOP), clipboard_format(CFSTR_PERFORMEDDROPEFFECT),
                   clipboard_format(CFSTR_LOGICALPERFORMEDDROPEFFECT), clipboard_format(CFSTR_PASTESUCCEEDED)};
        const HINSTANCE module = GetModuleHandleW(nullptr);
        const wchar_t* name = L"ArcForgeExplorerPromiseProbe";
        WNDCLASSW type{};
        type.hInstance = module;
        type.lpszClassName = name;
        type.lpfnWndProc = source_window;
        type.hCursor = LoadCursorW(nullptr, IDC_ARROW);
        type.hbrBackground = reinterpret_cast<HBRUSH>(COLOR_WINDOW + 1);
        require(RegisterClassW(&type) != 0, "Could not register the source window");
        const HWND source = CreateWindowExW(WS_EX_TOPMOST, name, L"Drag archive entries", WS_OVERLAPPEDWINDOW,
                                            38, 125, 195, 142, nullptr, nullptr, module, nullptr);
        require(source != nullptr, "Could not create the source window");
        ShowWindow(source, SW_SHOW);
        std::atomic<int> result{0};
        std::thread driver([&] {
            try {
                SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
                const auto target = output / L"Explorer Drop Target";
                const HWND explorer = open_explorer(target);
                for (unsigned index = 0; index < observations.size(); ++index) {
                    replay(source, explorer, target, output, index);
                }
                PostMessageW(explorer, WM_CLOSE, 0, 0);
            } catch (const std::exception& failure) {
                std::cerr << failure.what() << std::endl;
                // A failed assertion may leave OLE in its modal loop.
                TerminateProcess(GetCurrentProcess(), 1);
                result = 1;
            }
            PostMessageW(source, WM_CLOSE, 0, 0);
        });
        MSG message{};
        while (GetMessageW(&message, nullptr, 0, 0) > 0) {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        driver.join();
        OleUninitialize();
        return result.load();
    } catch (const std::exception& failure) {
        std::cerr << failure.what() << std::endl;
        return 1;
    }
}
