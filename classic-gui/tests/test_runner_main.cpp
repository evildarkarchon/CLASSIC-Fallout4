#include "test_suite_registry.h"

#include <cstdio>
#include <string_view>
#include <vector>

int main(int argc, char** argv)
{
    std::string_view requestedSuite;
    bool listSuites = false;
    std::vector<char*> filteredArgv;
    filteredArgv.reserve(static_cast<std::size_t>(argc) + 1);
    if (argc > 0) {
        filteredArgv.push_back(argv[0]);
    }

    for (int i = 1; i < argc; ++i) {
        const std::string_view arg(argv[i]);
        if (arg == "--suite" && i + 1 < argc) {
            requestedSuite = argv[++i];
        } else if (arg == "--list-suites") {
            listSuites = true;
        } else {
            filteredArgv.push_back(argv[i]);
        }
    }

    const auto& registry = classic_gui_tests::suiteRegistry();
    if (listSuites) {
        for (const auto& entry : registry) {
            std::fprintf(stdout, "%.*s\n", static_cast<int>(entry.name.size()), entry.name.data());
        }
        return 0;
    }

    if (requestedSuite.empty()) {
        std::fprintf(stderr, "Usage: %s --suite <suite-name> [QTest options...]\n", argc > 0 ? argv[0] : "runner");
        return 2;
    }

    for (const auto& entry : registry) {
        if (entry.name == requestedSuite) {
            const int filteredArgc = static_cast<int>(filteredArgv.size());
            filteredArgv.push_back(nullptr);
            return entry.run(filteredArgc, filteredArgv.data());
        }
    }

    std::fprintf(stderr, "Unknown classic-gui test suite: %.*s\n", static_cast<int>(requestedSuite.size()),
                 requestedSuite.data());
    return 2;
}
