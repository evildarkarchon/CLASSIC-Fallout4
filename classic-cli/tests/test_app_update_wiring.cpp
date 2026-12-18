#include <catch2/catch_test_macros.hpp>

#include <filesystem>
#include <fstream>
#include <sstream>
#include <string>

namespace {

std::string read_source(const char* relative_path) {
    const auto path = std::filesystem::path(__FILE__).parent_path().parent_path() / relative_path;
    std::ifstream file(path);
    REQUIRE(file.is_open());

    std::ostringstream buffer;
    buffer << file.rdbuf();
    return buffer.str();
}

} // namespace

TEST_CASE("App update CLI calls deepened check_app_updates without hardcoded repo coordinates", "[app_update]") {
    const std::string source = read_source("src/app_update.cpp");

    REQUIRE(source.find("classic::update::check_app_updates(") != std::string::npos);
    REQUIRE(source.find("check_app_notification") == std::string::npos);
    REQUIRE(source.find("\"evildarkarchon\"") == std::string::npos);
    REQUIRE(source.find("\"CLASSIC-Fallout4\"") == std::string::npos);
    REQUIRE(source.find("kOutcomeNotPublished") != std::string::npos);
    REQUIRE(source.find("kOutcomeFailed") != std::string::npos);
}

TEST_CASE("YAML update CLI calls deepened explicit-root bridge entry points without numeric tags", "[yaml_update]") {
    const std::string source = read_source("src/yaml_update.cpp");

    REQUIRE(source.find("classic::update::check_yaml_data_updates(") != std::string::npos);
    REQUIRE(source.find("classic::update::apply_yaml_data_updates(") != std::string::npos);
    REQUIRE(source.find("classic::update::rollback_yaml_data_updates()") != std::string::npos);
    REQUIRE(source.find("yaml_data_check_update") == std::string::npos);
    REQUIRE(source.find("yaml_data_apply_update") == std::string::npos);
    REQUIRE(source.find("yaml_data_rollback_update") == std::string::npos);
    REQUIRE(source.find("kYamlTag") == std::string::npos);
}
