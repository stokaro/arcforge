cmake_minimum_required(VERSION 3.22)
project(arcforge-alert-kde LANGUAGES CXX)

find_package(Qt6 6.8 REQUIRED COMPONENTS Widgets)
find_package(KF6ColorScheme 6.6 REQUIRED CONFIG)
find_package(KF6WindowSystem 6.0 REQUIRED CONFIG)

add_executable(arcforge-alert-kde main.cpp)
target_compile_features(arcforge-alert-kde PRIVATE cxx_std_17)
target_link_libraries(arcforge-alert-kde PRIVATE Qt6::Widgets KF6::ColorScheme KF6::WindowSystem)
if(KF6WindowSystem_VERSION VERSION_GREATER_EQUAL 6.14)
    target_compile_definitions(arcforge-alert-kde PRIVATE ARCFORGE_KDE_WAYLAND_MODAL=1)
endif()
install(TARGETS arcforge-alert-kde RUNTIME DESTINATION bin)
