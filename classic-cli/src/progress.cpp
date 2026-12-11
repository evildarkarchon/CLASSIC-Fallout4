#include "progress.h"
#include <algorithm>
#include <cmath>
#include <cstddef>
#include <fmt/format.h>
#include <sstream>
#include <vector>

namespace {
std::string key_for_thread(std::thread::id tid) {
    std::ostringstream out;
    out << tid;
    return out.str();
}
} // namespace

ProgressDisplay::ProgressDisplay(uint32_t total, const std::string& game)
    : total_(total)
    , game_(game)
    , start_time_(std::chrono::steady_clock::now()) {}

void ProgressDisplay::report_started(std::thread::id tid, const std::string& log_name) {
    report_started(key_for_thread(tid), log_name);
}

void ProgressDisplay::report_started(const std::string& key, const std::string& log_name) {
    std::lock_guard lock(inflight_mutex_);
    inflight_[key] = InFlightEntry{log_name, std::chrono::steady_clock::now()};
}

void ProgressDisplay::report_finished(std::thread::id tid) {
    report_finished(key_for_thread(tid));
}

void ProgressDisplay::report_finished(const std::string& key) {
    completed_.fetch_add(1, std::memory_order_relaxed);
    std::lock_guard lock(inflight_mutex_);
    inflight_.erase(key);
}

void ProgressDisplay::report_error(std::thread::id tid) {
    report_error(key_for_thread(tid));
}

void ProgressDisplay::report_error(const std::string& key) {
    completed_.fetch_add(1, std::memory_order_relaxed);
    errors_.fetch_add(1, std::memory_order_relaxed);
    std::lock_guard lock(inflight_mutex_);
    inflight_.erase(key);
}

void ProgressDisplay::report_progress(double percent) {
    const double clamped = std::isfinite(percent) ? std::clamp(percent, 0.0, 100.0) : 0.0;
    reported_progress_percent_.store(clamped, std::memory_order_relaxed);
    has_reported_progress_.store(true, std::memory_order_release);
}

double ProgressDisplay::progress_percent() const {
    if (has_reported_progress_.load(std::memory_order_acquire)) {
        return reported_progress_percent_.load(std::memory_order_relaxed);
    }
    const auto done = completed_.load(std::memory_order_relaxed);
    return (total_ > 0) ? std::clamp(static_cast<double>(done) / total_ * 100.0, 0.0, 100.0) : 0.0;
}

std::string ProgressDisplay::format_bar_line(double elapsed_seconds) const {
    const auto done = completed_.load(std::memory_order_relaxed);
    const double pct = progress_percent();
    constexpr int bar_width = 40;
    const int filled = std::clamp(static_cast<int>(pct / 100.0 * bar_width), 0, bar_width);

    std::string bar(static_cast<std::size_t>(filled), '=');
    if (filled < bar_width) {
        bar += '>';
        bar += std::string(static_cast<std::size_t>(bar_width - filled - 1), ' ');
    }

    return fmt::format("[{}] {:3.0f}% ({}/{}) | {:.1f}s elapsed", bar, pct, done, total_, elapsed_seconds);
}

void ProgressDisplay::render() {
    auto now = std::chrono::steady_clock::now();
    auto elapsed = std::chrono::duration<double>(now - start_time_).count();

    // Clear previously rendered lines
    for (int i = 0; i < last_rendered_lines_; ++i) {
        fmt::print("\x1b[A\x1b[2K");
    }

    int lines = 0;

    // Progress bar
    fmt::print("{}\n", format_bar_line(elapsed));
    ++lines;

    // In-flight list (only show logs processing for >1 second)
    std::vector<std::pair<std::string, double>> active;
    {
        std::lock_guard lock(inflight_mutex_);
        for (const auto& [tid, entry] : inflight_) {
            double dur = std::chrono::duration<double>(now - entry.start_time).count();
            if (dur > 1.0) {
                active.emplace_back(entry.log_name, dur);
            }
        }
    }

    if (!active.empty()) {
        // Sort by duration descending (longest first)
        std::sort(active.begin(), active.end(), [](const auto& a, const auto& b) { return a.second > b.second; });

        fmt::print("  In-flight:\n");
        ++lines;
        for (const auto& [name, dur] : active) {
            fmt::print("    {} ({:.1f}s)\n", name, dur);
            ++lines;
        }
    }

    last_rendered_lines_ = lines;
    std::fflush(stdout);
}

void ProgressDisplay::finish() {
    // Clear progress lines
    for (int i = 0; i < last_rendered_lines_; ++i) {
        fmt::print("\x1b[A\x1b[2K");
    }
    last_rendered_lines_ = 0;
    std::fflush(stdout);
}
