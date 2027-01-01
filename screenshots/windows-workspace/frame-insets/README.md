# DWM border margins in the extended title area

[Isolated Windows 11 ARM64 run](https://github.com/stokaro/arcforge/actions/runs/53203409324) · [Diagnostic source](https://github.com/stokaro/arcforge/blob/56b52ffa18e1ea29f81da018f3b26d407111d972/scripts/measure_caption_layout.py) · [Measured bounds and hit rows](measurement.json)

This is the separate verification application on build 26200.10251 in light mode at 150%, opening Field notes.zip. These frames illustrate an experiment outside the product build. The default control is compared to five successful calls to [DWMWA_BORDER_MARGINS](https://learn.microsoft.com/windows/win32/api/dwmapi/ne-dwmapi-dwmwindowattribute), setting the left, right and bottom distances to one physical pixel and the top to the value in each row. The [first run](https://github.com/stokaro/arcforge/actions/runs/53201877265) used zero on three sides and Windows rejected those combinations with E_INVALIDARG. All four must be positive for the override.

| Top inset | Caption group y, relative to visible frame | HTMAXBUTTON y at x 1428 |
| --- | ---: | ---: |
| [base](base-root.png) | 0 to 44 | 1 to 44 |
| [1](1-root.png) | 0 to 44 | 1 to 44 |
| [7](7-root.png) | -5 to 39 | 0 to 39 |
| [15](15-root.png) | -13 to 31 | 0 to 31 |
| [22](22-root.png) | -20 to 24 | 0 to 24 |
| [30](30-root.png) | -28 to 16 | 0 to 16 |

The glyphs moved toward the top and were progressively clipped. At 15 px, Minimize was centred at y 9. The original had y 22 and B02 asks for y 37. The inset also moved the right edge. The user can still maximize and restore from the surviving area. This approach was rejected.

[Hover](15-hover.png) · [Delayed hover](15-flyout.png) · [Maximized](15-max.png) · [Restored](15-restore.png) · [Win+Left](15-left.png)
