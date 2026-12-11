// SPDX-License-Identifier: MIT
//
// Shared filesystem helpers for standalone Catch2 CXX bridge test suites.

#pragma once

#include <catch2/catch_test_macros.hpp>

#include <atomic>
#include <chrono>
#include <cstdint>
#include <filesystem>
#include <fstream>
#include <iterator>
#include <map>
#include <string>
#include <string_view>
#include <system_error>

namespace classic::bridge_test {

namespace fs = std::filesystem;

/// Owns a unique temporary directory and removes it on destruction.
class TemporaryDirectory final {
public:
    explicit TemporaryDirectory(std::string_view prefix) {
        static std::atomic<std::uint64_t> counter{0};
        const auto tick = std::chrono::steady_clock::now().time_since_epoch().count();
        const auto seq = counter.fetch_add(1, std::memory_order_relaxed);
        path_ = fs::temp_directory_path() /
                (std::string(prefix) + "-" + std::to_string(tick) + "-" + std::to_string(seq));
        fs::create_directories(path_);
    }

    ~TemporaryDirectory() {
        std::error_code error;
        fs::remove_all(path_, error);
    }

    TemporaryDirectory(const TemporaryDirectory&) = delete;
    TemporaryDirectory& operator=(const TemporaryDirectory&) = delete;

    [[nodiscard]] const fs::path& path() const noexcept { return path_; }

private:
    fs::path path_;
};

/// Writes exact UTF-8 bytes to `path`, creating parent directories as needed.
inline void write_bytes(const fs::path& path, std::string_view content) {
    fs::create_directories(path.parent_path());
    std::ofstream output(path, std::ios::binary | std::ios::trunc);
    REQUIRE(output.is_open());
    output.write(content.data(), static_cast<std::streamsize>(content.size()));
    output.close();
    REQUIRE(static_cast<bool>(output));
}

/// Reads exact binary bytes from `path`.
inline std::string read_bytes(const fs::path& path) {
    std::ifstream input(path, std::ios::binary);
    REQUIRE(input.is_open());
    return {std::istreambuf_iterator<char>(input), std::istreambuf_iterator<char>()};
}

/// Captures relative paths and exact bytes of every regular file under `root`.
inline std::map<std::string, std::string> snapshot_files(const fs::path& root) {
    std::map<std::string, std::string> files;
    if (!fs::exists(root)) {
        return files;
    }
    for (const auto& entry : fs::recursive_directory_iterator(root)) {
        if (entry.is_regular_file()) {
            files.emplace(fs::relative(entry.path(), root).generic_string(), read_bytes(entry.path()));
        }
    }
    return files;
}

}  // namespace classic::bridge_test
