#include "typography.h"

#include <array>
#include <string>

#include <QApplication>
#include <QFont>
#include <QFontDatabase>
#include <QLatin1String>
#include <QString>

#include "classic_cxx_bridge/message.h"

namespace classic::gui {

namespace {

constexpr std::array<QLatin1String, 4> kBundledInterFaces = {
    QLatin1String(":/fonts/Inter/Inter-Regular.ttf"),
    QLatin1String(":/fonts/Inter/Inter-Italic.ttf"),
    QLatin1String(":/fonts/Inter/Inter-Bold.ttf"),
    QLatin1String(":/fonts/Inter/Inter-BoldItalic.ttf"),
};

} // namespace

void registerBundledFonts()
{
    for (const QLatin1String& resourcePath : kBundledInterFaces) {
        const int fontId = QFontDatabase::addApplicationFont(resourcePath);
        if (fontId == -1) {
            const std::string path(resourcePath.data(), static_cast<std::size_t>(resourcePath.size()));
            classic::message::log_warning(
                "Failed to register bundled Inter font resource '" + path +
                "' (QFontDatabase::addApplicationFont returned -1); falling back to system UI fonts.");
        }
    }
}

void installDefaultFont()
{
    QFont defaultFont(QStringLiteral("Inter"), 10);
    defaultFont.setStyleStrategy(QFont::PreferAntialias);
    defaultFont.setHintingPreference(QFont::PreferVerticalHinting);
    QApplication::setFont(defaultFont);
}

} // namespace classic::gui
