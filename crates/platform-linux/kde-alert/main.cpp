// SPDX-License-Identifier: MIT

// ArcForge's alert and archive password prompt under Plasma. It takes the
// options of the GTK helper, arcforge-alert-gtk: --heading, --body,
// --details, --response=ID:APPEARANCE:LABEL, --default, --close, --parent,
// --color-scheme and --dismiss-on-stdin=eof, plus --icon and --dismiss-role
// for an alert. It prints the chosen response's ID and a line break.
//
// With --field=LABEL it asks for an archive password (#49) with
// KPasswordDialog, or with KNewPasswordDialog when --confirm=LABEL asks for
// a new password; --retry=yes shows the body as the dialog's password
// error. After the default response it prints the ID and a line break,
// then the password and the confirmation, each followed by a NUL byte;
// KNewPasswordDialog accepts only matching fields, so the confirmation is
// the password. --remember=LABEL adds the choice to remember the password in
// the keyring: KPasswordDialog's own "Remember password" box, or a check box
// with LABEL under KNewPasswordDialog's fields, checked with
// --remember-checked=yes. After the text the helper then prints yes or no
// and a NUL byte. The text goes straight to standard output, a pipe to
// ArcForge, and never to standard error; no password is passed in.

#include <KColorSchemeManager>
#include <KNewPasswordDialog>
#include <KPasswordDialog>
#include <KWindowSystem>
#include <QApplication>
#include <QAbstractItemModel>
#include <QCheckBox>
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
#include <QTextDocument>
#include <QVBoxLayout>
#include <QWindow>

#include <cerrno>
#include <cstdio>
#include <cstring>
#include <memory>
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
    QString field;
    QString confirm;
    bool retry = false;
    QString remember;
    bool rememberChecked = false;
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
    request.field = options.take(QStringLiteral("field"));
    const bool password = !request.field.isEmpty();
    if (options.contains(QStringLiteral("confirm"))) {
        request.confirm = options.take(QStringLiteral("confirm"));
        if (!password || request.confirm.isEmpty()) {
            return false;
        }
    }
    if (options.contains(QStringLiteral("retry"))) {
        if (!password || options.take(QStringLiteral("retry")) != QStringLiteral("yes")) {
            return false;
        }
        request.retry = true;
    }
    if (options.contains(QStringLiteral("remember"))) {
        request.remember = options.take(QStringLiteral("remember"));
        if (!password || request.remember.isEmpty()) {
            return false;
        }
    }
    if (options.contains(QStringLiteral("remember-checked"))) {
        if (request.remember.isEmpty()
            || options.take(QStringLiteral("remember-checked")) != QStringLiteral("yes")) {
            return false;
        }
        request.rememberChecked = true;
    }
    if (!password) {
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
    // Enter in a password field must choose the response that returns it.
    if (password && request.initial == request.close) {
        return false;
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

bool writeAll(const char *data, qsizetype size) {
    while (size > 0) {
        const auto written = ::write(STDOUT_FILENO, data, static_cast<size_t>(size));
        if (written < 0) {
            if (errno == EINTR) {
                continue;
            }
            return false;
        }
        data += written;
        size -= written;
    }
    return true;
}

bool writeLine(const QString &id) {
    auto line = id.toUtf8();
    line.append('\n');
    return writeAll(line.constData(), line.size());
}

// The text, then a NUL byte; the UTF-8 copy is cleared after writing.
bool writeSecret(const QString &text) {
    auto bytes = text.toUtf8();
    const bool written = writeAll(bytes.constData(), bytes.size()) && writeAll("", 1);
    bytes.fill('\0');
    return written;
}

QString responseLabel(const Request &request, const QString &id) {
    for (const auto &response : request.responses) {
        if (response.id == id) {
            return response.label;
        }
    }
    return {};
}

void relabel(QDialogButtonBox *buttons, const Request &request) {
    if (!buttons) {
        return;
    }
    if (auto *accept = buttons->button(QDialogButtonBox::Ok)) {
        accept->setText(responseLabel(request, request.initial));
    }
    if (auto *cancel = buttons->button(QDialogButtonBox::Cancel)) {
        cancel->setText(responseLabel(request, request.close));
    }
}

// The labels read rich text; an archive name is shown as written.
QString plain(const QString &text) {
    return Qt::convertFromPlainText(text, Qt::WhiteSpaceNormal);
}

int askPassword(const Request &request) {
    std::unique_ptr<QDialog> owner;
    KPasswordDialog *existing = nullptr;
    KNewPasswordDialog *fresh = nullptr;
    QCheckBox *keep = nullptr;
    const bool remember = !request.remember.isEmpty();
    // After a wrong password the body is the dialog's error message.
    QString prompt = request.heading;
    if (!request.body.isEmpty() && !request.retry) {
        prompt += QStringLiteral("\n\n");
        prompt += request.body;
    }
    if (request.confirm.isEmpty()) {
        existing = new KPasswordDialog(nullptr,
                                       remember ? KPasswordDialog::ShowKeepPassword : KPasswordDialog::NoFlags);
        owner.reset(existing);
        existing->setPrompt(plain(prompt));
        if (remember) {
            existing->setKeepPassword(request.rememberChecked);
        }
        if (request.retry && !request.body.isEmpty()) {
            existing->showErrorMessage(plain(request.body), KPasswordDialog::PasswordError);
        }
        relabel(existing->buttonBox(), request);
    } else {
        fresh = new KNewPasswordDialog;
        owner.reset(fresh);
        fresh->setPrompt(plain(prompt));
        fresh->setAllowEmptyPasswords(false);
        auto *buttons = fresh->findChild<QDialogButtonBox *>();
        relabel(buttons, request);
        if (remember) {
            // KNewPasswordDialog has no box of its own: one goes above its
            // buttons, as KPasswordDialog places its own.
            auto *layout = qobject_cast<QBoxLayout *>(fresh->layout());
            if (!layout) {
                std::fputs("arcforge-alert-kde: the new password dialog has no layout to extend\n", stderr);
                return 3;
            }
            keep = new QCheckBox(qtMnemonic(request.remember), fresh);
            keep->setChecked(request.rememberChecked);
            const auto index = buttons ? layout->indexOf(buttons) : -1;
            layout->insertWidget(index, keep);
        }
    }
    QDialog *dialog = owner.get();
    dialog->setWindowTitle(QStringLiteral("ArcForge"));
    dialog->setWindowModality(Qt::WindowModal);
    dialog->winId();
    if (!attach(dialog->windowHandle(), request.parent)) {
        std::fputs("arcforge-alert-kde: the window backend cannot attach the requested parent\n", stderr);
        return 3;
    }

    QSocketNotifier dismissal(STDIN_FILENO, QSocketNotifier::Read);
    dismissOnParentExit(dismissal, *dialog, request.dismissOnEof);
    bool written = false;
    if (dialog->exec() == QDialog::Accepted) {
        const auto password = existing ? existing->password() : fresh->password();
        written = writeLine(request.initial) && writeSecret(password);
        if (fresh) {
            written = written && writeSecret(password);
        }
        if (remember) {
            const bool kept = existing ? existing->keepPassword() : keep->isChecked();
            written = written && writeSecret(kept ? QStringLiteral("yes") : QStringLiteral("no"));
        }
    } else {
        written = writeLine(request.close);
    }
    if (!written) {
        std::fputs("arcforge-alert-kde: could not print the answer\n", stderr);
        return 1;
    }
    return 0;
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
        if (!request.dismissOnEof || !request.field.isEmpty()) {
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
    if (!request.field.isEmpty()) {
        return askPassword(request);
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
