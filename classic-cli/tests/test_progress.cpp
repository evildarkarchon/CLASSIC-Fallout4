#include <catch2/catch_test_macros.hpp>

#include "progress.h"

#include <limits>
#include <string>
#include <thread>

TEST_CASE("ProgressDisplay construction", "[progress]") {
    ProgressDisplay progress(10, "Fallout4");
    REQUIRE(progress.completed() == 0);
    REQUIRE(progress.errors() == 0);
}

TEST_CASE("ProgressDisplay tracking", "[progress]") {
    ProgressDisplay progress(5, "Fallout4");
    auto tid = std::this_thread::get_id();

    SECTION("report_finished increments completed count") {
        progress.report_started(tid, "crash-01.log");
        progress.report_finished(tid);
        REQUIRE(progress.completed() == 1);
        REQUIRE(progress.errors() == 0);
    }

    SECTION("report_error increments both completed and error counts") {
        progress.report_started(tid, "crash-02.log");
        progress.report_error(tid);
        REQUIRE(progress.completed() == 1);
        REQUIRE(progress.errors() == 1);
    }

    SECTION("multiple completions accumulate") {
        for (int i = 0; i < 5; ++i) {
            progress.report_started(tid, "crash-0" + std::to_string(i) + ".log");
            progress.report_finished(tid);
        }
        REQUIRE(progress.completed() == 5);
        REQUIRE(progress.errors() == 0);
    }

    SECTION("mixed successes and errors") {
        progress.report_started(tid, "crash-01.log");
        progress.report_finished(tid);

        progress.report_started(tid, "crash-02.log");
        progress.report_error(tid);

        progress.report_started(tid, "crash-03.log");
        progress.report_finished(tid);

        REQUIRE(progress.completed() == 3);
        REQUIRE(progress.errors() == 1);
    }
}

TEST_CASE("ProgressDisplay tracks logical scan entries", "[progress]") {
    ProgressDisplay progress(2, "Fallout4");

    progress.report_started("0", "crash-01.log");
    progress.report_started("1", "crash-02.log");
    progress.report_finished("0");
    progress.report_error("1");

    REQUIRE(progress.completed() == 2);
    REQUIRE(progress.errors() == 1);
}

TEST_CASE("ProgressDisplay thread safety", "[progress]") {
    constexpr uint32_t total = 100;
    ProgressDisplay progress(total, "Skyrim");

    // Simulate concurrent workers reporting from different threads
    std::vector<std::thread> workers;
    constexpr int num_workers = 4;
    constexpr int tasks_per_worker = total / num_workers;

    for (int w = 0; w < num_workers; ++w) {
        workers.emplace_back([&progress, w, tasks_per_worker] {
            auto tid = std::this_thread::get_id();
            for (int i = 0; i < tasks_per_worker; ++i) {
                std::string name = "crash-w" + std::to_string(w) + "-" + std::to_string(i) + ".log";
                progress.report_started(tid, name);
                // Simulate brief work
                std::this_thread::yield();
                if (i % 10 == 9) {
                    progress.report_error(tid);
                } else {
                    progress.report_finished(tid);
                }
            }
        });
    }

    for (auto& w : workers) {
        w.join();
    }

    REQUIRE(progress.completed() == total);
    // Each worker has tasks_per_worker/10 errors (indices 9, 19, 24)
    // tasks_per_worker = 25, error indices: 9, 19 => wait, 25 tasks per worker, i%10==9 means i=9,19 => 2 per worker
    // Actually: i goes 0..24, i%10==9 means i=9 and i=19 => 2 errors per worker => 8 total
    REQUIRE(progress.errors() == num_workers * 2);
}

TEST_CASE("ProgressDisplay render and finish", "[progress]") {
    // These methods write to stdout with ANSI escapes.
    // We just verify they don't crash -- output validation
    // is handled by the PowerShell integration tests.
    ProgressDisplay progress(3, "Fallout4");
    auto tid = std::this_thread::get_id();

    progress.report_started(tid, "crash-01.log");
    progress.render();
    progress.report_finished(tid);
    progress.render();
    progress.finish();

    REQUIRE(progress.completed() == 1);
}

TEST_CASE("ProgressDisplay uses bridge-reported percent while keeping lifecycle counts", "[progress]") {
    ProgressDisplay progress(2, "Fallout4");

    progress.report_started("0", "crash-01.log");
    progress.report_progress(4.0);
    REQUIRE(progress.completed() == 0);
    REQUIRE(progress.progress_percent() == 4.0);
    REQUIRE(progress.format_bar_line(1.2).find("  4% (0/2) | 1.2s elapsed") != std::string::npos);

    // Mid-log phase updates advance the bar without incrementing completed counts.
    progress.report_progress(41.0);
    REQUIRE(progress.completed() == 0);
    REQUIRE(progress.progress_percent() == 41.0);
    REQUIRE(progress.format_bar_line(2.5).find(" 41% (0/2) | 2.5s elapsed") != std::string::npos);

    progress.report_finished("0");
    progress.report_progress(50.0);
    REQUIRE(progress.completed() == 1);
    REQUIRE(progress.format_bar_line(3.0).find(" 50% (1/2) | 3.0s elapsed") != std::string::npos);

    progress.report_finished("1");
    progress.report_progress(100.0);
    REQUIRE(progress.completed() == 2);
    REQUIRE(progress.format_bar_line(4.0).find("100% (2/2) | 4.0s elapsed") != std::string::npos);

    // Out-of-range and non-finite inputs clamp cleanly.
    progress.report_progress(150.0);
    REQUIRE(progress.progress_percent() == 100.0);
    progress.report_progress(-5.0);
    REQUIRE(progress.progress_percent() == 0.0);
    progress.report_progress(std::numeric_limits<double>::quiet_NaN());
    REQUIRE(progress.progress_percent() == 0.0);
}
