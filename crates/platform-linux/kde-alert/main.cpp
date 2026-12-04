// SPDX-License-Identifier: MIT

#include <KColorSchemeManager>
#include <KWindowSystem>
#include <QApplication>
#include <QAbstractItemModel>
#include <QDialogButtonBox>
#include <QDir>
#include <QLabel>
#include <QLineEdit>
#include <QMap>
#include <QMessageBox>
#include <QPluginLoader>
#include <QPushButton>
#include <QRegularExpression>
#include <QSocketNotifier>
#include <QStringDecoder>
#include <QVBoxLayout>
#include <QWindow>

#include <cerrno>
#include <cstdio>
#include <cstring>
#include <unistd.h>

namespace {
struct Response {
    QString id;
    QString label;
    QMessageBox::ButtonRole role;
};

struct Request {
    QString heading;
    QString body;
    QString details;
    QString close;
    QString initial;
    QString parent;
    QList<Response> responses;
    QMessageBox::Icon icon = QMessageBox::Information;
    QMessageBox::ButtonRole closeRole = QMessageBox::RejectRole;
    Qt::ColorScheme scheme = Qt::ColorScheme::Unknown;
    bool dismissOnEof = false;
};

QString qtMnemonic(const QString &label) {
    QString result;
    for (qsizetype index = 0; index < label.size(); ++index) {
        const auto character = label[index];
        if (character == '_') {
            if (index + 1 < label.size() && label[index + 1] == '_') {
                result += '_';
                ++index;
            } else {
                result += '&';
            }
        } else {
            if (character == '&') {
                result += '&';
            }
            result += character;
        }
    }
    return result;
}

bool parseResponse(const QString &value, Request &request) {
    const auto first = value.indexOf(':');
    const auto second = value.indexOf(':', first + 1);
    if (first < 1 || second <= first || second + 1 == value.size()) {
        return false;
    }
    const auto id = value.left(first);
    static const QRegularExpression identifier(QStringLiteral("\\A[a-z0-9-]+\\z"));
    if (!identifier.match(id).hasMatch()) {
        return false;
    }
    for (const auto &response : request.responses) {
        if (response.id == id) {
            return false;
        }
    }
    const auto appearance = value.mid(first + 1, second - first - 1);
    auto role = QMessageBox::ActionRole;
    if (appearance == QStringLiteral("suggested")) {
        role = QMessageBox::AcceptRole;
    } else if (appearance == QStringLiteral("destructive")) {
        role = QMessageBox::DestructiveRole;
    } else if (appearance != QStringLiteral("default")) {
        return false;
    }
    request.responses.append({id, qtMnemonic(value.mid(second + 1)), role});
    return true;
}

bool parse(int argc, char **argv, Request &request, int first) {
    QMap<QString, QString> options;
    for (int index = first; index < argc; ++index) {
        const auto argument = QString::fromUtf8(argv[index]);
        const auto equals = argument.indexOf('=');
        if (!argument.startsWith(QStringLiteral("--")) || equals < 3) {
            return false;
        }
        const auto option = argument.mid(2, equals - 2);
        const auto value = argument.mid(equals + 1);
        if (option == QStringLiteral("response")) {
            if (!parseResponse(value, request)) {
                return false;
            }
        } else {
            if (options.contains(option)) {
                return false;
            }
            options.insert(option, value);
        }
    }
    request.heading = options.take(QStringLiteral("heading"));
    request.body = options.take(QStringLiteral("body"));
    request.details = options.take(QStringLiteral("details"));
    request.close = options.take(QStringLiteral("close"));
    request.initial = options.take(QStringLiteral("default"));
    request.parent = options.take(QStringLiteral("parent"));
    const auto icon = options.take(QStringLiteral("icon"));
    if (icon == QStringLiteral("question")) {
        request.icon = QMessageBox::Question;
    } else if (icon == QStringLiteral("warning")) {
        request.icon = QMessageBox::Warning;
    } else if (icon == QStringLiteral("error")) {
        request.icon = QMessageBox::Critical;
    } else if (icon == QStringLiteral("information")) {
        request.icon = QMessageBox::Information;
    } else {
        return false;
    }
    const auto dismissRole = options.take(QStringLiteral("dismiss-role"));
    if (dismissRole == QStringLiteral("accept")) {
        request.closeRole = QMessageBox::AcceptRole;
    } else if (dismissRole != QStringLiteral("reject")) {
        return false;
    }
    if (options.contains(QStringLiteral("color-scheme"))) {
        const auto scheme = options.take(QStringLiteral("color-scheme"));
        if (scheme == QStringLiteral("light")) {
            request.scheme = Qt::ColorScheme::Light;
        } else if (scheme == QStringLiteral("dark")) {
            request.scheme = Qt::ColorScheme::Dark;
        } else {
            return false;
        }
    }
    if (options.contains(QStringLiteral("dismiss-on-stdin"))) {
        request.dismissOnEof = options.take(QStringLiteral("dismiss-on-stdin")) == QStringLiteral("eof");
        if (!request.dismissOnEof) {
            return false;
        }
    }
    bool hasClose = false;
    bool hasInitial = false;
    for (const auto &response : request.responses) {
        hasClose |= response.id == request.close && response.role != QMessageBox::DestructiveRole;
        hasInitial |= response.id == request.initial && response.role != QMessageBox::DestructiveRole;
    }
    return options.isEmpty() && !request.heading.isEmpty() && !request.parent.isEmpty()
        && hasClose && hasInitial;
}

bool applyColorScheme(Qt::ColorScheme scheme) {
    if (scheme == Qt::ColorScheme::Unknown) {
        return true;
    }
    auto *manager = KColorSchemeManager::instance();
    const auto id = (scheme == Qt::ColorScheme::Dark) ? QStringLiteral("BreezeDark") : QStringLiteral("BreezeLight");
    const auto index = manager->indexForSchemeId(id);
    if (!index.isValid()) {
        return false;
    }
    manager->setAutosaveChanges(false);
    manager->activateScheme(index);
    return true;
}

#ifdef ARCFORGE_KDE_WAYLAND_MODAL
bool hasWaylandWindowSystemPlugin() {
    for (const auto &path : QCoreApplication::libraryPaths()) {
        const auto pluginPath = QDir(path).filePath(QStringLiteral("kf6/kwindowsystem/KF6WindowSystemKWaylandPlugin.so"));
        if (!QPluginLoader(pluginPath).metaData().isEmpty()) {
            return true;
        }
    }
    return false;
}
#endif

bool attach(QWindow *window, const QString &parent) {
    if (!window) {
        return false;
    }
    if (parent.startsWith(QStringLiteral("x11:")) && KWindowSystem::isPlatformX11()) {
        bool valid = false;
        const auto xid = parent.mid(4).toUInt(&valid, 16);
        if (valid && xid != 0) {
            KWindowSystem::setMainWindow(window, static_cast<WId>(xid));
            return window->transientParent() != nullptr;
        }
    }
#ifdef ARCFORGE_KDE_WAYLAND_MODAL
    if (parent.startsWith(QStringLiteral("wayland:")) && parent.size() > 8
        && KWindowSystem::isPlatformWayland() && hasWaylandWindowSystemPlugin()) {
        KWindowSystem::setMainWindow(window, parent.mid(8));
        return true;
    }
#endif
    return false;
}

void dismissOnParentExit(QSocketNotifier &dismissal, QDialog &dialog, bool enabled) {
    dismissal.setEnabled(enabled);
    QObject::connect(&dismissal, &QSocketNotifier::activated, &dialog, [&] {
        char buffer[128];
        const auto count = ::read(STDIN_FILENO, buffer, sizeof(buffer));
        if (count == 0 || (count < 0 && errno != EINTR && errno != EAGAIN)) {
            dismissal.setEnabled(false);
            dialog.reject();
        }
    });
}

int openPath(const Request &request, const QString &draft) {
    constexpr int maxLength = 16'384;
    if (draft.size() > maxLength) {
        return 2;
    }
    QDialog dialog;
    dialog.setWindowTitle(request.heading);
    dialog.setWindowModality(Qt::WindowModal);
    auto *layout = new QVBoxLayout(&dialog);
    auto *label = new QLabel(QStringLiteral("Archive &path"), &dialog);
    auto *entry = new QLineEdit(&dialog);
    auto *buttons = new QDialogButtonBox(QDialogButtonBox::Open | QDialogButtonBox::Cancel, &dialog);
    auto *open = buttons->button(QDialogButtonBox::Open);
    label->setBuddy(entry);
    layout->addWidget(label);
    layout->addWidget(entry);
    layout->addWidget(buttons);
    dialog.setMinimumWidth(dialog.fontMetrics().averageCharWidth() * 48);

    entry->setMaxLength(maxLength);
    entry->setText(draft);
    open->setEnabled(!entry->text().isEmpty());
    open->setDefault(true);
    QObject::connect(entry, &QLineEdit::textChanged, open, [open](const QString &text) {
        open->setEnabled(!text.isEmpty());
    });
    QObject::connect(buttons, &QDialogButtonBox::accepted, &dialog, &QDialog::accept);
    QObject::connect(buttons, &QDialogButtonBox::rejected, &dialog, &QDialog::reject);
    entry->selectAll();
    entry->setFocus();

    dialog.winId();
    if (!attach(dialog.windowHandle(), request.parent)) {
        return 3;
    }
    QSocketNotifier dismissal(STDIN_FILENO, QSocketNotifier::Read);
    dismissOnParentExit(dismissal, dialog, true);
    const auto initial = entry->text();
    const auto accepted = dialog.exec() == QDialog::Accepted && !entry->text().isEmpty();
    const auto current = entry->text();
    const auto edited = current != initial;
    std::printf("%s%s\n", accepted ? "open" : "cancel", edited ? "-edited" : "");
    if (edited) {
        const auto utf8 = current.toUtf8();
        std::fwrite(utf8.constData(), 1, static_cast<size_t>(utf8.size()), stdout);
    }
    return 0;
}
}

int main(int argc, char **argv) {
    Request request;
    const bool pathEntry = argc > 1 && std::strcmp(argv[1], "--open-path") == 0;
    if (!parse(argc, argv, request, pathEntry ? 2 : 1)) {
        std::fputs("arcforge-alert-kde: invalid alert request\n", stderr);
        return 2;
    }

    QString draft;
    if (pathEntry) {
        if (!request.dismissOnEof) {
            return 2;
        }
        QByteArray encoded;
        int next = std::getchar();
        while (next != 0 && next != EOF && encoded.size() < 65'536) {
            encoded.append(static_cast<char>(next));
            next = std::getchar();
        }
        QStringDecoder decoder(QStringDecoder::Utf8, QStringConverter::Flag::ConvertInitialBom);
        draft = decoder(encoded);
        if (next != 0 || decoder.hasError()) {
            return 2;
        }
    }

    int toolkitArgc = 1;
    char *toolkitArgv[] = {argv[0], nullptr};
    QApplication application(toolkitArgc, toolkitArgv);
    application.setApplicationName(QStringLiteral("ArcForge"));
    application.setDesktopFileName(QStringLiteral("org.stokaro.arcforge"));
    if (!applyColorScheme(request.scheme)) {
        std::fputs("arcforge-alert-kde: the requested Breeze color scheme is unavailable\n", stderr);
        return 3;
    }

    if (pathEntry) {
        return openPath(request, draft);
    }

    QMessageBox dialog;
    dialog.setWindowTitle(QStringLiteral("ArcForge"));
    dialog.setOption(QMessageBox::Option::DontUseNativeDialog);
    dialog.setWindowModality(Qt::WindowModal);
    dialog.setIcon(request.icon);
    dialog.setTextFormat(Qt::PlainText);
    dialog.setText(request.heading);
    if (!request.body.isEmpty()) {
        dialog.setInformativeText(request.body);
    }
    dialog.setDetailedText(request.details);
    QMap<QAbstractButton *, QString> ids;
    QPushButton *cancel = nullptr;
    for (const auto &response : request.responses) {
        const bool closes = response.id == request.close;
        auto *button = dialog.addButton(response.label, closes ? request.closeRole : response.role);
        ids.insert(button, response.id);
        if (response.id == request.initial) {
            dialog.setDefaultButton(button);
        }
        if (closes) {
            cancel = button;
            dialog.setEscapeButton(button);
        }
    }

    dialog.winId();
    if (!attach(dialog.windowHandle(), request.parent)) {
        std::fputs("arcforge-alert-kde: the window backend cannot attach the requested parent\n", stderr);
        return 3;
    }

    QSocketNotifier dismissal(STDIN_FILENO, QSocketNotifier::Read);
    dismissal.setEnabled(request.dismissOnEof);
    QObject::connect(&dismissal, &QSocketNotifier::activated, &dialog, [&] {
        char buffer[128];
        const auto count = ::read(STDIN_FILENO, buffer, sizeof(buffer));
        if (count == 0 || (count < 0 && errno != EINTR && errno != EAGAIN)) {
            dismissal.setEnabled(false);
            cancel->click();
        }
    });
    dialog.exec();
    const auto answer = ids.value(dialog.clickedButton(), request.close).toUtf8();
    std::puts(answer.constData());
    return 0;
}
