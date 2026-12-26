cmake_minimum_required(VERSION 3.20)
project(exile_package_manager LANGUAGES CXX)

option(EPKG_BUILD_TESTS "Build PackageManager host regression tests" ON)

add_library(exile_pkg_core
    src/sha256.cpp
    src/package_manager.cpp
)
target_include_directories(exile_pkg_core PUBLIC include)
target_compile_features(exile_pkg_core PUBLIC cxx_std_17)
target_compile_options(exile_pkg_core PRIVATE -Wall -Wextra -Wpedantic -Werror)

add_executable(epkg src/epkg_main.cpp)
target_link_libraries(epkg PRIVATE exile_pkg_core)
target_compile_options(epkg PRIVATE -Wall -Wextra -Wpedantic -Werror)

if(EPKG_BUILD_TESTS)
    enable_testing()
    add_executable(package_manager_tests tests/package_manager_tests.cpp)
    target_link_libraries(package_manager_tests PRIVATE exile_pkg_core)
    target_compile_options(package_manager_tests PRIVATE -Wall -Wextra -Wpedantic -Werror)
    add_test(NAME package_manager_tests COMMAND package_manager_tests)
endif()
