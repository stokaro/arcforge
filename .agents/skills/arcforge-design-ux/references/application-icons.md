## Application icons

Preserve the supplied brand mark across platforms. Adapt material, silhouette,
and optical size to the platform's launcher. For macOS, use the Apple app icon
grid and compare the running icon in Cmd+Tab alongside system apps. Measure the
visible tile as a share of the full source canvas. The
full-bleed cross-platform mark made ArcForge too large in the switcher. A
separate macOS artwork can use depth, material, and lighting while preserving
the mark at small sizes. [Apple's app icon guidance](https://developer.apple.com/design/human-interface-guidelines/app-icons/)

Keep the macOS master's multiple sizes in the app bundle's ICNS. For an
eframe bundle launch, explicit empty `IconData` lets AppKit use the bundle.
An unset icon triggers eframe's own default. Set an intentional running icon
through `NSApplication.applicationIconImage` and keep Finder's artwork in
the bundle catalog and ICNS. Verify the same installed copy in Finder,
in the Dock while running, and in Cmd+Tab. Check the glass against a
contrasting backdrop to confirm its alpha survives the handoff.
[AppKit application icon](https://developer.apple.com/documentation/appkit/nsapplication/applicationiconimage)

Current macOS can place a backing tile around a legacy ICNS. Compare the
visible bounds in Dock and Cmd+Tab alongside system icons. For dynamic
materials, compile the layered `.icon` with `actool`, use the emitted
`CFBundleIconName`, and retain the generated ICNS for older macOS releases.
An already padded raster can appear as a smaller tile inside the
catalog's enclosure. Adjust the artwork layer to meet the enclosure and
inspect a rendered icon from `NSWorkspace.icon(forFile:)` on the real
package. Compare the running icon in the launcher as a separate check.
The default Finder icon can render opaque even when a layer has translucency.
[Apple Icon Composer](https://developer.apple.com/icon-composer/)

On Windows, verify the multi-size ICO and use Shell lookup on the executable
before launch. On Linux, match the desktop entry, icon names, and Wayland app
ID. Install the color mark and a named symbolic asset for themed contexts
such as GNOME High Contrast. Check both through the desktop icon theme.
[ArcForge packaging](../../../../docs/release.md#application-icon) · [GNOME application icons](https://developer.gnome.org/hig/guidelines/app-icons.html)
