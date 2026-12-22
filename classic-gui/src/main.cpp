// CLASSIC C++ Qt 6 GUI — Application Entry Point
//
// Initializes the Rust runtime (ONE RUNTIME RULE), creates the Qt application,
// and shows the main window. The Rust runtime lives for the entire process lifetime.

#include <QApplication>
#include <QDir>
#include <QFile>
#include <QIcon>

#include "app/mainwindow.h"
#include "app/typography.h"

#include "core/rust_qt_bridge.h"

#include "classic_cxx_bridge/config.h"
#include "classic_cxx_bridge/message.h"
#include "classic_cxx_bridge/runtime.h"
#include "rust/cxx.h"

#ifdef _WIN32
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#endif

/// Finds `CLASSIC Data/graphics/CLASSIC.ico` under the Installation Root.
///
/// Config owns the one Installation Root search (the same one `MainWindow::findDataRoot()`
/// uses), so the icon lookup supplies only the executable folder and working directory rather
/// than keeping its own candidate list. Runs before the Rust runtime starts, which is fine:
/// the locator only inspects the filesystem. Returns an empty string when there is no
/// Installation Root or it holds no icon; the window then keeps Qt's default icon.
static QString findIcon()
{
    const QByteArray executableDir = QCoreApplication::applicationDirPath().toUtf8();
    const QByteArray workingDir = QDir::currentPath().toUtf8();
    const QString installationRoot = classic::toQString(classic::config::locate_installation_root(
        rust::Str(executableDir.constData(), static_cast<std::size_t>(executableDir.size())),
        rust::Str(workingDir.constData(), static_cast<std::size_t>(workingDir.size()))));
    if (installationRoot.isEmpty()) {
        return {};
    }

    const QString iconPath = QDir(installationRoot).filePath(QStringLiteral("CLASSIC Data/graphics/CLASSIC.ico"));
    return QFile::exists(iconPath) ? iconPath : QString{};
}

int main(int argc, char* argv[])
{
    QApplication app(argc, argv);
    app.setApplicationName(QStringLiteral("CLASSIC"));

    // Bring the logging bridge online before any helper that might emit a
    // warning (font registration, update checks, etc.).
    classic::message::init_logging();

    // Register the bundled Inter font family and install it as the process-wide
    // default QFont. Non-fatal: failures log a warning through the bridge and
    // the QSS fallback chain ("Inter", "Segoe UI Variable", "Segoe UI",
    // sans-serif) renders the GUI for that session.
    classic::gui::registerBundledFonts();
    classic::gui::installDefaultFont();

    // Set window icon
    QString iconPath = findIcon();
    if (!iconPath.isEmpty()) {
        app.setWindowIcon(QIcon(iconPath));
    }

    // Initialize Rust runtime (ONE RUNTIME RULE: single Tokio runtime for the process)
    classic::runtime::init_runtime();

    // `CLASSIC_GUI_VERSION` is baked at configure time by CMake, which
    // parses `CLASSIC_Info.version` directly from
    // `CLASSIC Data/databases/CLASSIC Main.yaml` — the install-immutable
    // bundled YAML is the documented single source of truth for the
    // installed binary's version (see `classic-gui/CMakeLists.txt`).
    // Sourcing the version this way — instead of via a runtime
    // cache-preferring Main YAML loader under
    // `classic_config_core::installed_yaml_data` — guarantees a per-user
    // YAML data update cannot move `QApplication::applicationVersion()`
    // ahead of the actual installed executable, which would otherwise
    // misclassify stale binaries as up-to-date in the app-update
    // notification check. Mirrors how the CLI defines `CLASSIC_CLI_VERSION`
    // and how the TUI's `build.rs` emits `env!("CLASSIC_APP_VERSION")`. The
    // runtime Installed YAML Data selector stays responsible for *data*
    // decisions (provenance selection, schema gating) but MUST NOT be the
    // source of truth for binary identity.
#ifndef CLASSIC_GUI_VERSION
#error "CLASSIC_GUI_VERSION must be defined by the build system (see classic-gui/CMakeLists.txt)"
#endif
    app.setApplicationVersion(QStringLiteral(CLASSIC_GUI_VERSION));

    // Create and show the main window
    MainWindow window;
    window.show();

    int result = app.exec();

    // Signal shutdown intent (no-op — runtime lives for process lifetime)
    classic::runtime::shutdown_runtime();

    return result;
}
