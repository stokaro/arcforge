# The input bundle was already built and inspected by xtask.
%global debug_package %{nil}
%global _build_id_links none
%global __os_install_post %{nil}
%global _binary_filedigest_algorithm 8
%global source_date_epoch_from_changelog 0
Name: arcforge
Version: @VERSION@
Release: 1
Summary: Desktop archive manager and command-line tools
# See the dependency, font, and renderer notices shipped under %%license.
License: Apache-2.0 AND Bitstream-Vera AND BSD-2-Clause AND BSD-3-Clause AND CC0-1.0 AND ISC AND MIT AND MIT-0 AND MPL-2.0 AND OFL-1.1 AND Ubuntu-font-1.0 AND Unicode-3.0 AND Zlib AND bzip2-1.0.6
URL: https://github.com/stokaro/arcforge
Requires: desktop-file-utils, fuse3, glib2, hicolor-icon-theme, shared-mime-info
Requires: libEGL.so.1()(64bit), libGL.so.1()(64bit), mesa-dri-drivers, mesa-libEGL
Requires: libwayland-client.so.0()(64bit), libwayland-egl.so.1()(64bit)
Requires: libX11.so.6()(64bit), libX11-xcb.so.1()(64bit), libXcursor.so.1()(64bit)
Requires: libXi.so.6()(64bit), libXrandr.so.2()(64bit)
Requires: libxkbcommon.so.0()(64bit), libxkbcommon-x11.so.0()(64bit)
Recommends: xdg-desktop-portal

%description
Browse, preview, extract, and edit archives with ArcForge.

%install
mkdir -p "%{buildroot}"
cp -a -- "$ARCFORGE_RPM_PAYLOAD/." "%{buildroot}/"

%pre
# /usr/bin/afc is ArcForge's command-line program. Another program of that
# name is never replaced: RPM refuses one of another package, and this
# refuses one that no package owns.
if { [ -e /usr/bin/afc ] || [ -L /usr/bin/afc ]; } && ! rpm -qf /usr/bin/afc >/dev/null 2>&1; then
    echo "arcforge: /usr/bin/afc is another program, which no package owns. ArcForge does not replace it. Move it away, then install ArcForge again." >&2
    exit 1
fi

%files
%defattr(-,root,root,-)
/usr/bin/arcforge
/usr/bin/afc
/usr/bin/arcforge-alert-gtk
/usr/share/applications/org.stokaro.arcforge.desktop
/usr/share/applications/org.stokaro.arcforge.folder.desktop
/usr/share/mime/packages/org.stokaro.arcforge.xml
%dir /usr/share/kio
%dir /usr/share/kio/servicemenus
%attr(0755,root,root) /usr/share/kio/servicemenus/org.stokaro.arcforge.compress.desktop
%attr(0755,root,root) /usr/share/kio/servicemenus/org.stokaro.arcforge.archive-actions.desktop
%attr(0755,root,root) /usr/share/kio/servicemenus/org.stokaro.arcforge.folder-action.desktop
/usr/share/icons/hicolor/scalable/apps/org.stokaro.arcforge.svg
/usr/share/icons/hicolor/*/apps/org.stokaro.arcforge.png
/usr/share/icons/hicolor/scalable/mimetypes/application-*.svg
/usr/share/icons/hicolor/*/mimetypes/application-*.png
/usr/share/icons/hicolor/symbolic/apps/org.stokaro.arcforge-symbolic.svg
%doc /usr/share/doc/arcforge
%license /usr/share/licenses/arcforge
