# AirEdit icons

| Family | Upstream revision | License |
| --- | --- | --- |
| Hugeicons Free Stroke Rounded | [@hugeicons/core-free-icons 4.5.1](https://www.npmjs.com/package/@hugeicons/core-free-icons/v/4.5.1) | [MIT](../licenses/Hugeicons.txt) |
| Material Icon Theme | [`fc676cab6b20f7db908c22bebc518a51349bf8e0` (v5.41.0)](https://github.com/material-extensions/vscode-material-icon-theme/tree/fc676cab6b20f7db908c22bebc518a51349bf8e0/icons) | [MIT](../licenses/Material-Icon-Theme.txt) |
| Devicon · C, C++, C# | [v2.16.0](https://github.com/devicons/devicon/tree/6910f0503efdd315c8f9b858234310c06e04d9c0/icons) | [MIT](../licenses/Devicon.txt) |

This directory contains only the upstream SVG files referenced by [the Rust registry](../../src/icons.rs). The Java and database shapes were adapted from their corresponding Material Icon Theme assets for the approved AirEdit visual design. The JSP asset is the Material document shape tinted orange. AirEdit converts the selected Hugeicons shapes to local SVGs and tints them with theme colors at render time. The small circle uses a solid fill for unsaved tabs. The End action uses a rotated Hugeicons ArrowRight02 above an end line so it remains distinct from a dropdown. The regular expression control pairs the center stroke of Hugeicons Asterisk with a small dot in place of the outer bubble. AirEdit adjusts Material colors where the original colors have low contrast against a surface. File icons identify filenames and extensions independently of syntax highlighting.

All three full upstream license texts, including their copyright and permission notices, are embedded in the executable and available through **Third-party Icon Licenses**.
