cmake_minimum_required(VERSION 3.22)
project(arcforge-alert-kde LANGUAGES CXX)

find_package(Qt6 6.8 REQUIRED COMPONENTS Widgets)
find_package(KF6ColorScheme 6.6 REQUIRED CONFIG)
find_package(KF6WindowSystem 6.0 REQUIRED CONFIG)

add_executable(arcforge-alert-kde main.cpp)
target_compile_features(arcforge-alert-kde PRIVATE cxx_std_17)
target_link_libraries(arcforge-alert-kde PRIVATE Qt6::Widgets KF6::ColorScheme KF6::WindowSystem)

set(kde_wayland_modal OFF)
if(KF6WindowSystem_VERSION VERSION_GREATER_EQUAL 6.14)
    set(kde_wayland_modal ON)
elseif(KF6WindowSystem_VERSION VERSION_EQUAL 6.13 AND NOT CMAKE_CROSSCOMPILING)
    # Debian 13 backported external xdg-dialog modality in 6.13.0-2.
    # Check the package that owns the actual CMake config we resolved.
    # https://bugs.debian.org/1107346
    execute_process(COMMAND dpkg-query --search "${KF6WindowSystem_CONFIG}"
        OUTPUT_VARIABLE windowsystem_owner ERROR_QUIET OUTPUT_STRIP_TRAILING_WHITESPACE)
    if(windowsystem_owner MATCHES "^(libkf6windowsystem-dev(:[a-z0-9-]+)?): ")
        execute_process(COMMAND dpkg-query --show "--showformat=\${db:Status-Status} \${Version}"
            "${CMAKE_MATCH_1}"
            OUTPUT_VARIABLE windowsystem_package ERROR_QUIET OUTPUT_STRIP_TRAILING_WHITESPACE)
        if(windowsystem_package MATCHES "^installed 6[.]13[.]0-2([+](deb13u|b)[0-9]+)?$")
            set(kde_wayland_modal ON)
        endif()
    endif()
endif()

if(kde_wayland_modal)
    target_compile_definitions(arcforge-alert-kde PRIVATE ARCFORGE_KDE_WAYLAND_MODAL=1)
endif()
install(TARGETS arcforge-alert-kde RUNTIME DESTINATION bin)
