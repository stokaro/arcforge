# B02 at the original 1536 × 921 size

[Reference](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B02.png) · [Windows 11 ARM64](../final-zip-arm64/B02.png) · [Windows Server 2025 x64](../final-zip-x64/B02.png) · [Desktop comparison](README.md)

The origin is the upper left pixel of the whole DWM image, including the frame. The table gives RGB values at individual points in the source PNGs. The full RGBA counts below include the icons, artwork, archive data, type rendering, gradients, antialiasing and outer borders. Each release executable has the same SHA-256 digest as its corresponding Narrator replay.

| Sample | x | y | B02 | ARM64 | x64 |
| --- | ---: | ---: | --- | --- | --- |
| Title background | 727 | 9 | #E8EBF6 | #E8EBF6 | #E8EBF6 |
| Search top border | 764 | 14 | #DDE1E8 | #DDE1E8 | #DDE1E8 |
| Search fill | 764 | 32 | #F9FBFD | #F9FBFD | #F9FBFD |
| Search bottom rule | 764 | 59 | #A3A5A7 | #A3A5A7 | #A3A5A7 |
| Extract | 581 | 101 | #0066C1 | #0066C1 | #0066C1 |
| Command strip divider | 848 | 143 | #E1E3E9 | #E0E2E7 | #E0E2E7 |
| Footer divider | 709 | 872 | #E0E2E7 | #E0E2E7 | #E0E2E7 |
| Footer fill | 709 | 897 | #F5F7F9 | #F5F7F9 | #F5F7F9 |

The B02 frame differs at 424,089 of 1,414,656 points on ARM64 and 424,088 on x64. The earlier Windows 11 ARM64 image at 1fe062e1 differed at 425,124. The lower search rule had the same color but crossed x 764 at y 58. The display scale now determines the one-DIP frame inset, rounded to the closest physical pixel. At 150% this moves the rule to y 59. In the box 505 ≤ x < 1025 and 10 ≤ y < 63 the number of differing pixels went from 17,795 to 16,760. This change also reduced the whole-frame D03 mismatch by 77 on ARM64 and increased the C05 mismatch by one.

The strong blue part of Extract spans x 353–593, y 86–131 in all three images when blue exceeds red by over 120 in x 335–595, y 73–143. Including lighter edges with a threshold of 70 extends the reference one pixel up and one pixel right. The command divider sample also differs. The system icons sit 15 physical pixels higher than the example. All three native hit targets returned the expected codes on both operating systems. None of these observations implies exact image parity.

## Desktop interruption

The [first two attempts](../zip-routes-60/README.md) lost focus to an update prompt on the hosted Windows 11 image. [Waiting before the run](https://github.com/stokaro/arcforge/actions/runs/53138522560) also failed before the driver could send a key. The [completed comparison](https://github.com/stokaro/arcforge/actions/runs/53139458259) waits for the document to regain the foreground before label clicks and key sequences. It keeps both the click ownership check and the keyboard guard. All runs used the same two ZIPs.

The x64 images were byte identical on the first two runs. On the final x64 run the only additional differences from those frames were two pixels on the outer bottom border in each of B01, B02, C05 and H01, and three in D03.
