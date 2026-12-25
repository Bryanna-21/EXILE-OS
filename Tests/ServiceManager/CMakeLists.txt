cmake_minimum_required(VERSION 3.16)
project(EXILEServiceManagerTests LANGUAGES CXX)

enable_testing()
add_subdirectory(../../Userland/Services/ServiceManager service-manager)
add_executable(service_manager_tests service_manager_tests.cpp)
target_link_libraries(service_manager_tests PRIVATE exile_service_manager)
target_compile_options(service_manager_tests PRIVATE -Wall -Wextra -Wpedantic -Werror -UNDEBUG)
add_test(NAME service_manager_tests COMMAND service_manager_tests)
