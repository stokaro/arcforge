cmake_minimum_required(VERSION 3.22)
project(arcforge-alert-kde LANGUAGES CXX)

find_package(Qt6 6.8 REQUIRED COMPONENTS Widgets)
find_package(KF6ColorScheme 6.6 REQUIRED CONFIG)
find_package(KF6WindowSystem 6.0 REQUIRED CONFIG)
# KPasswordDialog and KNewPasswordDialog, the password prompts of KDE
# applications; setRevealPasswordMode and buttonBox exist since 6.0.
find_package(KF6WidgetsAddons 6.0 REQUIRED CONFIG)

add_executable(arcforge-alert-kde main.cpp)
target_compile_features(arcforge-alert-kde PRIVATE cxx_std_17)
target_link_libraries(arcforge-alert-kde PRIVATE Qt6::Widgets KF6::ColorScheme KF6::WindowSystem
    KF6::WidgetsAddons)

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

if(DEFINED ARCFORGE_DEBIAN_VERSION)
    if(CMAKE_CROSSCOMPILING OR NOT kde_wayland_modal)
        message(FATAL_ERROR "The Debian companion package needs native KWindowSystem Wayland modality support")
    endif()
    install(TARGETS arcforge-alert-kde RUNTIME DESTINATION libexec/arcforge)
    install(FILES "${CMAKE_CURRENT_SOURCE_DIR}/../../../LICENSE"
        DESTINATION share/doc/arcforge-alert-kde RENAME copyright)
    set(CPACK_GENERATOR DEB)
    set(CPACK_PACKAGING_INSTALL_PREFIX /usr)
    set(CPACK_INSTALL_DEFAULT_DIRECTORY_PERMISSIONS
        OWNER_READ OWNER_WRITE OWNER_EXECUTE GROUP_READ GROUP_EXECUTE WORLD_READ WORLD_EXECUTE)
    set(CPACK_PACKAGE_NAME arcforge-alert-kde)
    set(CPACK_PACKAGE_VERSION "${ARCFORGE_DEBIAN_VERSION}")
    set(CPACK_PACKAGE_DESCRIPTION_SUMMARY "Native Breeze confirmation dialogs for ArcForge")
    set(CPACK_DEBIAN_FILE_NAME DEB-DEFAULT)
    set(CPACK_DEBIAN_PACKAGE_MAINTAINER "ArcForge developers")
    set(CPACK_DEBIAN_PACKAGE_HOMEPAGE "https://github.com/stokaro/arcforge")
    set(CPACK_DEBIAN_PACKAGE_SECTION utils)
    set(CPACK_DEBIAN_PACKAGE_SHLIBDEPS ON)
    # These platform/style plugins load at runtime, so dpkg-shlibdeps cannot see them.
    set(CPACK_DEBIAN_PACKAGE_DEPENDS "libkf6windowsystem6 (>= 6.13.0-2), qt6-wayland, libqt6svg6, kde-style-breeze")
    set(CPACK_DEBIAN_PACKAGE_RECOMMENDS "plasma-integration")
    include(CPack)
else()
    install(TARGETS arcforge-alert-kde RUNTIME DESTINATION bin)
endif()
