cmake_minimum_required(VERSION 3.20)
project(exile_service_manager LANGUAGES CXX)

option(SM_BUILD_TESTS "Build ServiceManager host regression tests" OFF)

add_library(exile_service_manager
    src/service_manager.cpp
)
target_include_directories(exile_service_manager
    PUBLIC include
)
target_compile_features(exile_service_manager PUBLIC cxx_std_17)
target_compile_options(exile_service_manager PRIVATE -Wall -Wextra -Wpedantic -Werror)

if(SM_BUILD_TESTS)
    enable_testing()
    add_executable(service_manager_tests
        tests/service_manager_tests.cpp
    )
    target_link_libraries(service_manager_tests PRIVATE exile_service_manager)
    target_compile_options(service_manager_tests PRIVATE -Wall -Wextra -Wpedantic -Werror)
    add_test(NAME service_manager_tests COMMAND service_manager_tests)
endif()
