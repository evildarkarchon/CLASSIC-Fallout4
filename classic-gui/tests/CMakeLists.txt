find_package(Qt6 QUIET COMPONENTS Test)
if(NOT Qt6Test_FOUND)
    message(STATUS "Qt6::Test not found -- classic-gui unit tests disabled")
    return()
endif()

set(CLASSIC_GUI_TEST_TIMEOUT_SECONDS 600 CACHE STRING
    "Timeout (seconds) for classic-gui CTest tests")

set(_classic_gui_qt_bin_dir "")
foreach(_bin_candidate
        "${Qt6_DIR}/../../bin"
        "${Qt6_DIR}/../../../bin"
        "${QT_HOST_PATH}/bin")
    if(EXISTS "${_bin_candidate}")
        set(_classic_gui_qt_bin_dir "${_bin_candidate}")
        break()
    endif()
endforeach()

if(_classic_gui_qt_bin_dir STREQUAL "")
    set(_classic_gui_qt_bin_dir "${Qt6_DIR}/../../../bin")
endif()

set(_classic_gui_qt_plugins_dir "")
foreach(_plugins_candidate
        "${Qt6_DIR}/../../Qt6/plugins"
        "${Qt6_DIR}/../../plugins"
        "${Qt6_DIR}/../../../plugins")
    if(EXISTS "${_plugins_candidate}/platforms")
        set(_classic_gui_qt_plugins_dir "${_plugins_candidate}")
        break()
    endif()
endforeach()

if(_classic_gui_qt_plugins_dir STREQUAL "")
    set(_classic_gui_qt_plugins_dir "${Qt6_DIR}/../../plugins")
endif()

set(_classic_gui_qt_platforms_dir "${_classic_gui_qt_plugins_dir}/platforms")

set(CLASSIC_GUI_TEST_QPA_PLATFORM "offscreen")
set(_classic_gui_qoffscreen_found FALSE)
foreach(_plugin_file
        qoffscreen.dll
        libqoffscreen.so
        libqoffscreen.dylib
        qoffscreen)
    if(EXISTS "${_classic_gui_qt_platforms_dir}/${_plugin_file}")
        set(_classic_gui_qoffscreen_found TRUE)
        break()
    endif()
endforeach()

set(_classic_gui_qminimal_found FALSE)
foreach(_plugin_file
        qminimal.dll
        libqminimal.so
        libqminimal.dylib
        qminimal)
    if(EXISTS "${_classic_gui_qt_platforms_dir}/${_plugin_file}")
        set(_classic_gui_qminimal_found TRUE)
        break()
    endif()
endforeach()

if(NOT _classic_gui_qoffscreen_found)
    if(_classic_gui_qminimal_found)
        set(CLASSIC_GUI_TEST_QPA_PLATFORM "minimal")
    else()
        message(FATAL_ERROR
            "classic-gui tests require a headless Qt platform plugin (offscreen or minimal), "
            "but neither was found in ${_classic_gui_qt_platforms_dir}")
    endif()
endif()

message(STATUS
    "classic-gui tests: QT_PLUGIN_PATH=${_classic_gui_qt_plugins_dir}, QT_QPA_PLATFORM=${CLASSIC_GUI_TEST_QPA_PLATFORM}")

# Consolidate the 22 Qt Test suites into two runner executables while keeping
# every individual CTest name and per-suite process isolation:
#   - classic-gui-unit-tests: bridge-free widget/core/audit tests (no Rust link)
#   - classic-gui-bridge-tests: all bridge-linked tests, linking `classic-gui-core`
#     (and therefore `classic_cpp_bridge.lib`) once instead of 14 separate times.
function(register_classic_gui_qt_suite runner suite_name)
    add_test(NAME ${suite_name} COMMAND ${runner} --suite ${suite_name})
    set_tests_properties(${suite_name} PROPERTIES
        ENVIRONMENT "QT_QPA_PLATFORM=${CLASSIC_GUI_TEST_QPA_PLATFORM};QT_PLUGIN_PATH=${_classic_gui_qt_plugins_dir};QT_QPA_PLATFORM_PLUGIN_PATH=${_classic_gui_qt_platforms_dir}"
        ENVIRONMENT_MODIFICATION "PATH=path_list_prepend:${_classic_gui_qt_bin_dir}"
        TIMEOUT ${CLASSIC_GUI_TEST_TIMEOUT_SECONDS}
    )
endfunction()

add_executable(classic-gui-unit-tests
    test_runner_main.cpp
    test_suite_registry.h
    test_reportmetadatawidget.cpp
    test_reportlistwidget.cpp
    test_signalhub.cpp
    test_threadmanager.cpp
    test_mainwindow_geometry.cpp
    test_scan_settings_wiring.cpp
    test_display_label_audit.cpp
    test_yaml_update_wiring.cpp
    # Small bridge-free production files under test
    ${CMAKE_SOURCE_DIR}/src/widgets/reportmetadatawidget.cpp
    ${CMAKE_SOURCE_DIR}/src/widgets/reportlistwidget.cpp
    ${CMAKE_SOURCE_DIR}/src/core/signalhub.cpp
    ${CMAKE_SOURCE_DIR}/src/core/threadmanager.cpp
)

target_include_directories(classic-gui-unit-tests PRIVATE
    ${CMAKE_SOURCE_DIR}/src
    ${CMAKE_CURRENT_SOURCE_DIR}
)

target_link_libraries(classic-gui-unit-tests PRIVATE
    Qt6::Test
    Qt6::Widgets
)

if(MSVC)
    target_compile_options(classic-gui-unit-tests PRIVATE /utf-8 /W4)
endif()

target_precompile_headers(classic-gui-unit-tests PRIVATE
    <QApplication>
    <QCoreApplication>
    <QDir>
    <QFile>
    <QSignalSpy>
    <QString>
    <QTemporaryDir>
    <QWidget>
    <QtTest/QtTest>
)

foreach(_unit_suite IN ITEMS
    classic-gui-test-reportmetadata
    classic-gui-test-reportlist
    classic-gui-test-signalhub
    classic-gui-test-threadmanager
    classic-gui-test-mainwindow-geometry
    classic-gui-test-scan-settings-wiring
    classic-gui-test-display-label-audit
    classic-gui-test-yaml-update-wiring
)
    register_classic_gui_qt_suite(classic-gui-unit-tests ${_unit_suite})
endforeach()

add_executable(classic-gui-bridge-tests
    test_runner_main.cpp
    test_suite_registry.h
    test_markdownviewer.cpp
    test_resultscontroller.cpp
    test_guiusersettings.cpp
    test_settingsdialog_behavior.cpp
    test_scanrunpresentation.cpp
    test_localignorerecoveryprompt.cpp
    test_scancontroller_recovery.cpp
    test_recoverypromptnonblocking.cpp
    test_scanworker_cancellation.cpp
    test_scanworker_launch.cpp
    test_yaml_update_bridge.cpp
    test_gamefilesworker.cpp
    test_papyrusmonitor.cpp
    test_backupcontroller.cpp
)

target_include_directories(classic-gui-bridge-tests PRIVATE
    ${CMAKE_CURRENT_SOURCE_DIR}
)

target_link_libraries(classic-gui-bridge-tests PRIVATE
    Qt6::Test
    classic-gui-core
)

if(MSVC)
    target_compile_options(classic-gui-bridge-tests PRIVATE /utf-8 /W4)
endif()

target_precompile_headers(classic-gui-bridge-tests PRIVATE
    <QApplication>
    <QCoreApplication>
    <QDir>
    <QFile>
    <QSignalSpy>
    <QString>
    <QTemporaryDir>
    <QWidget>
    <QtTest/QtTest>
)

foreach(_bridge_suite IN ITEMS
    classic-gui-test-markdownviewer
    classic-gui-test-resultscontroller
    classic-gui-test-gui-user-settings
    classic-gui-test-settings-dialog-behavior
    classic-gui-test-scan-run-presentation
    classic-gui-test-local-ignore-recovery-prompt
    classic-gui-test-scancontroller-recovery
    classic-gui-test-recovery-prompt-nonblocking
    classic-gui-test-scanworker-cancellation
    classic-gui-test-scanworker-launch
    classic-gui-test-yaml-update-bridge
    classic-gui-test-gamefilesworker
    classic-gui-test-papyrusmonitor
    classic-gui-test-backupcontroller
)
    register_classic_gui_qt_suite(classic-gui-bridge-tests ${_bridge_suite})
endforeach()
