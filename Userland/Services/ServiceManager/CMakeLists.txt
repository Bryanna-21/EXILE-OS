add_library(exile_service_manager
    src/service_manager.cpp
)
target_include_directories(exile_service_manager
    PUBLIC include
)
target_compile_features(exile_service_manager PUBLIC cxx_std_17)
target_compile_options(exile_service_manager PRIVATE -Wall -Wextra -Wpedantic -Werror)
