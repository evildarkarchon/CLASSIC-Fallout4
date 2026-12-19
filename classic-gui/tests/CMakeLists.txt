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

function(add_classic_gui_qt_test target)
    add_executable(${target}
        ${ARGN}
    )

    target_include_directories(${target} PRIVATE
        ${CMAKE_SOURCE_DIR}/src
    )

    target_link_libraries(${target} PRIVATE
        Qt6::Test
        Qt6::Widgets
    )

    if(MSVC)
        target_compile_options(${target} PRIVATE /utf-8 /W4)
    endif()

    add_test(NAME ${target} COMMAND ${target})
    set_tests_properties(${target} PROPERTIES
        ENVIRONMENT "QT_QPA_PLATFORM=${CLASSIC_GUI_TEST_QPA_PLATFORM};QT_PLUGIN_PATH=${_classic_gui_qt_plugins_dir};QT_QPA_PLATFORM_PLUGIN_PATH=${_classic_gui_qt_platforms_dir}"
        ENVIRONMENT_MODIFICATION "PATH=path_list_prepend:${_classic_gui_qt_bin_dir}"
        TIMEOUT ${CLASSIC_GUI_TEST_TIMEOUT_SECONDS}
    )
endfunction()

function(link_classic_gui_rust_bridge target)
    target_link_libraries(${target} PRIVATE
        classic_cxx_bridge
    )

    if(WIN32)
        target_link_libraries(${target} PRIVATE
            ws2_32
            bcrypt
            userenv
            ntdll
            advapi32
            crypt32
            secur32
            ncrypt
            shell32
            ole32
            synchronization
        )
    endif()
endfunction()

add_classic_gui_qt_test(classic-gui-test-reportmetadata
    test_reportmetadatawidget.cpp
    ${CMAKE_SOURCE_DIR}/src/widgets/reportmetadatawidget.cpp
)

add_classic_gui_qt_test(classic-gui-test-reportlist
    test_reportlistwidget.cpp
    ${CMAKE_SOURCE_DIR}/src/core/reportpathkey.cpp
    ${CMAKE_SOURCE_DIR}/src/widgets/reportlistwidget.cpp
)

add_classic_gui_qt_test(classic-gui-test-signalhub
    test_signalhub.cpp
    ${CMAKE_SOURCE_DIR}/src/core/signalhub.cpp
)

add_classic_gui_qt_test(classic-gui-test-threadmanager
    test_threadmanager.cpp
    ${CMAKE_SOURCE_DIR}/src/core/threadmanager.cpp
)

add_classic_gui_qt_test(classic-gui-test-markdownviewer
    test_markdownviewer.cpp
    ${CMAKE_SOURCE_DIR}/src/widgets/markdownviewer.cpp
)
link_classic_gui_rust_bridge(classic-gui-test-markdownviewer)

add_classic_gui_qt_test(classic-gui-test-resultscontroller
    test_resultscontroller.cpp
    ${CMAKE_SOURCE_DIR}/src/controllers/resultscontroller.cpp
    ${CMAKE_SOURCE_DIR}/src/core/reportpathkey.cpp
    ${CMAKE_SOURCE_DIR}/src/core/signalhub.cpp
    ${CMAKE_SOURCE_DIR}/src/widgets/reportlistwidget.cpp
    ${CMAKE_SOURCE_DIR}/src/widgets/markdownviewer.cpp
    ${CMAKE_SOURCE_DIR}/src/widgets/reportmetadatawidget.cpp
)
link_classic_gui_rust_bridge(classic-gui-test-resultscontroller)

add_classic_gui_qt_test(classic-gui-test-mainwindow-geometry
    test_mainwindow_geometry.cpp
)

add_classic_gui_qt_test(classic-gui-test-gamepathutils
    test_gamepathutils.cpp
)

add_classic_gui_qt_test(classic-gui-test-gui-user-settings
    test_guiusersettings.cpp
    ${CMAKE_SOURCE_DIR}/src/core/guiusersettings.cpp
)
link_classic_gui_rust_bridge(classic-gui-test-gui-user-settings)

add_classic_gui_qt_test(classic-gui-test-settings-dialog-behavior
    test_settingsdialog_behavior.cpp
    ${CMAKE_SOURCE_DIR}/src/app/settingsdialog.cpp
    ${CMAKE_SOURCE_DIR}/src/core/guiusersettings.cpp
    ${CMAKE_SOURCE_DIR}/src/core/signalhub.cpp
    ${CMAKE_SOURCE_DIR}/src/widgets/toggleswitch.cpp
    ${CMAKE_SOURCE_DIR}/src/workers/updateworker.cpp
    ${CMAKE_SOURCE_DIR}/src/workers/yamlupdateworker.cpp
)
target_link_libraries(classic-gui-test-settings-dialog-behavior PRIVATE Qt6::Network)
link_classic_gui_rust_bridge(classic-gui-test-settings-dialog-behavior)

add_classic_gui_qt_test(classic-gui-test-scan-settings-wiring
    test_scan_settings_wiring.cpp
)

add_classic_gui_qt_test(classic-gui-test-scan-run-presentation
    test_scanrunpresentation.cpp
    ${CMAKE_SOURCE_DIR}/src/workers/scanrunpresentation.cpp
)
link_classic_gui_rust_bridge(classic-gui-test-scan-run-presentation)

# Local Ignore recovery dialog behavior. Drives the real modal prompt so the offered choices, the
# non-destructive default, and every dismissal path are asserted at runtime rather than by grepping
# mainwindow.cpp for button labels.
add_classic_gui_qt_test(classic-gui-test-local-ignore-recovery-prompt
    test_localignorerecoveryprompt.cpp
    ${CMAKE_SOURCE_DIR}/src/app/localignorerecoveryprompt.cpp
    ${CMAKE_SOURCE_DIR}/src/workers/scanrunpresentation.cpp
)
link_classic_gui_rust_bridge(classic-gui-test-local-ignore-recovery-prompt)

# ScanController's GUI-thread handoff for a paused recovery, exercised across a real worker thread.
add_classic_gui_qt_test(classic-gui-test-scancontroller-recovery
    test_scancontroller_recovery.cpp
    ${CMAKE_SOURCE_DIR}/src/controllers/scancontroller.cpp
    ${CMAKE_SOURCE_DIR}/src/core/signalhub.cpp
    ${CMAKE_SOURCE_DIR}/src/core/threadmanager.cpp
    ${CMAKE_SOURCE_DIR}/src/workers/scanworker.cpp
    ${CMAKE_SOURCE_DIR}/src/workers/scanlaunch.cpp
    ${CMAKE_SOURCE_DIR}/src/workers/scanrunpresentation.cpp
)
link_classic_gui_rust_bridge(classic-gui-test-scancontroller-recovery)

# Non-blocking evidence for the paused-recovery prompt. The two cases above each cover one half of
# the seam -- the real dialog on the GUI thread, and the worker-thread marshalling with a stub -- so
# neither can show that the GUI thread keeps servicing its own event queue while the real modal is
# up. This joins them and measures the loop with timers, queued calls, and repaints.
add_classic_gui_qt_test(classic-gui-test-recovery-prompt-nonblocking
    test_recoverypromptnonblocking.cpp
    ${CMAKE_SOURCE_DIR}/src/app/localignorerecoveryprompt.cpp
    ${CMAKE_SOURCE_DIR}/src/controllers/scancontroller.cpp
    ${CMAKE_SOURCE_DIR}/src/core/signalhub.cpp
    ${CMAKE_SOURCE_DIR}/src/core/threadmanager.cpp
    ${CMAKE_SOURCE_DIR}/src/workers/scanworker.cpp
    ${CMAKE_SOURCE_DIR}/src/workers/scanlaunch.cpp
    ${CMAKE_SOURCE_DIR}/src/workers/scanrunpresentation.cpp
)
link_classic_gui_rust_bridge(classic-gui-test-recovery-prompt-nonblocking)

add_classic_gui_qt_test(classic-gui-test-scanworker-cancellation
    test_scanworker_cancellation.cpp
    ${CMAKE_SOURCE_DIR}/src/workers/scanworker.cpp
    ${CMAKE_SOURCE_DIR}/src/workers/scanlaunch.cpp
    ${CMAKE_SOURCE_DIR}/src/workers/scanrunpresentation.cpp
)
link_classic_gui_rust_bridge(classic-gui-test-scanworker-cancellation)

# Real runs launched through Crash Log Scan Launch: the Installation Root base folder, FCX Mode
# running instead of refusing, and launch diagnostics reaching the user.
add_classic_gui_qt_test(classic-gui-test-scanworker-launch
    test_scanworker_launch.cpp
    ${CMAKE_SOURCE_DIR}/src/workers/scanworker.cpp
    ${CMAKE_SOURCE_DIR}/src/workers/scanlaunch.cpp
    ${CMAKE_SOURCE_DIR}/src/workers/scanrunpresentation.cpp
)
link_classic_gui_rust_bridge(classic-gui-test-scanworker-launch)

# YAML Data bridge round-trip for the GUI counterpart.
# Exercises the first-party `classic::update::yaml_data_*` helpers through
# the same CXX header the GUI controllers use, while the test file also keeps
# a small lower-level compatibility smoke check.
add_classic_gui_qt_test(classic-gui-test-yaml-update-bridge
    test_yaml_update_bridge.cpp
)
link_classic_gui_rust_bridge(classic-gui-test-yaml-update-bridge)

# Vocabulary Display Label source audit. Reads GUI sources as text rather than
# linking them, so it needs neither the Rust bridge nor the widget libraries
# even though the code it audits is bridge-linked.
add_classic_gui_qt_test(classic-gui-test-display-label-audit
    test_display_label_audit.cpp
)

# yaml-update-delivery Section 12 wiring — source-inspection tests that
# verify SettingsDialog and classic-cli consume the bridge correctly (button
# wiring, Update Check setting forwarding, confirm-before-apply ordering).
# Does NOT link the Rust bridge because it reads source files rather than
# exercising FFI at runtime.
add_classic_gui_qt_test(classic-gui-test-yaml-update-wiring
    test_yaml_update_wiring.cpp
)

# Runtime GameFilesWorker test exercising unpacked DDS and BA2 DX10 texture
# compliance across the CXX bridge against checked-in binary fixtures.
add_classic_gui_qt_test(classic-gui-test-gamefilesworker
    test_gamefilesworker.cpp
    ${CMAKE_SOURCE_DIR}/src/workers/gamefilesworker.cpp
)
link_classic_gui_rust_bridge(classic-gui-test-gamefilesworker)

# Runtime Papyrus Monitor lifecycle test exercising PapyrusWorker, PapyrusDialog,
# and MainWindow end-to-end against real temporary Papyrus.0.log files across
# the CXX bridge.
add_classic_gui_qt_test(classic-gui-test-papyrusmonitor
    test_papyrusmonitor.cpp
    ${CMAKE_SOURCE_DIR}/src/app/mainwindow.cpp
    ${CMAKE_SOURCE_DIR}/src/app/localignorerecoveryprompt.cpp
    ${CMAKE_SOURCE_DIR}/src/app/errordialog.cpp
    ${CMAKE_SOURCE_DIR}/src/app/settingsdialog.cpp
    ${CMAKE_SOURCE_DIR}/src/app/aboutdialog.cpp
    ${CMAKE_SOURCE_DIR}/src/app/papyrusdialog.cpp
    ${CMAKE_SOURCE_DIR}/src/app/pathdialog.cpp
    ${CMAKE_SOURCE_DIR}/src/app/typography.cpp
    ${CMAKE_SOURCE_DIR}/src/core/signalhub.cpp
    ${CMAKE_SOURCE_DIR}/src/core/featurecontext.cpp
    ${CMAKE_SOURCE_DIR}/src/core/threadmanager.cpp
    ${CMAKE_SOURCE_DIR}/src/core/guiusersettings.cpp
    ${CMAKE_SOURCE_DIR}/src/core/reportpathkey.cpp
    ${CMAKE_SOURCE_DIR}/src/workers/scanworker.cpp
    ${CMAKE_SOURCE_DIR}/src/workers/scanlaunch.cpp
    ${CMAKE_SOURCE_DIR}/src/workers/scanrunpresentation.cpp
    ${CMAKE_SOURCE_DIR}/src/workers/gamefilesworker.cpp
    ${CMAKE_SOURCE_DIR}/src/workers/papyrusworker.cpp
    ${CMAKE_SOURCE_DIR}/src/workers/updateworker.cpp
    ${CMAKE_SOURCE_DIR}/src/workers/yamlupdateworker.cpp
    ${CMAKE_SOURCE_DIR}/src/widgets/reportlistwidget.cpp
    ${CMAKE_SOURCE_DIR}/src/widgets/markdownviewer.cpp
    ${CMAKE_SOURCE_DIR}/src/widgets/reportmetadatawidget.cpp
    ${CMAKE_SOURCE_DIR}/src/widgets/adaptiveprogressbar.cpp
    ${CMAKE_SOURCE_DIR}/src/widgets/toggleswitch.cpp
    ${CMAKE_SOURCE_DIR}/src/controllers/scancontroller.cpp
    ${CMAKE_SOURCE_DIR}/src/controllers/gamefilescontroller.cpp
    ${CMAKE_SOURCE_DIR}/src/controllers/backupcontroller.cpp
    ${CMAKE_SOURCE_DIR}/src/controllers/resultscontroller.cpp
)
target_link_libraries(classic-gui-test-papyrusmonitor PRIVATE Qt6::Network)
link_classic_gui_rust_bridge(classic-gui-test-papyrusmonitor)
