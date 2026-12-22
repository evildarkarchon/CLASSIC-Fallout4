#pragma once

#include <QApplication>
#include <QCoreApplication>
#include <QtTest/QtTest>

#include <string_view>
#include <vector>

namespace classic_gui_tests {

using SuiteRunnerFn = int (*)(int argc, char** argv);

struct SuiteEntry {
    std::string_view name;
    SuiteRunnerFn run;
};

inline std::vector<SuiteEntry>& suiteRegistry()
{
    static std::vector<SuiteEntry> registry;
    return registry;
}

struct SuiteRegistrar {
    SuiteRegistrar(std::string_view name, SuiteRunnerFn run)
    {
        suiteRegistry().push_back(SuiteEntry{name, run});
    }
};

} // namespace classic_gui_tests

#define CLASSIC_GUI_REGISTER_QT_TEST(SuiteName, TestClass)                     \
    namespace {                                                                \
    int run_##TestClass(int argc, char** argv)                                 \
    {                                                                          \
        QApplication::setAttribute(Qt::AA_Use96Dpi, true);                     \
        QApplication app(argc, argv);                                          \
        app.setAttribute(Qt::AA_Use96Dpi, true);                               \
        TestClass tc;                                                          \
        QTEST_SET_MAIN_SOURCE_PATH                                             \
        return QTest::qExec(&tc, argc, argv);                                  \
    }                                                                          \
    const ::classic_gui_tests::SuiteRegistrar registrar_##TestClass(           \
        SuiteName, &run_##TestClass);                                          \
    }

#define CLASSIC_GUI_REGISTER_QT_GUILESS_TEST(SuiteName, TestClass)             \
    namespace {                                                                \
    int run_##TestClass(int argc, char** argv)                                 \
    {                                                                          \
        QCoreApplication app(argc, argv);                                      \
        TestClass tc;                                                          \
        QTEST_SET_MAIN_SOURCE_PATH                                             \
        return QTest::qExec(&tc, argc, argv);                                  \
    }                                                                          \
    const ::classic_gui_tests::SuiteRegistrar registrar_##TestClass(           \
        SuiteName, &run_##TestClass);                                          \
    }
