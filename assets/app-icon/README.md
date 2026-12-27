# AirEdit icon

The master is [source.png](source.png). The selected artwork is the lower-left folded ribbon from the six-icon sheet. The built-in image_gen tool isolated the artwork and refined the center in a second pass. The desktop master has a transparent perimeter and an opaque white tile. Run `python3 scripts/app-icons.py` on macOS from the project root to refresh the PNG, ICO and ICNS renditions.

Run `python3 scripts/check-branding.py` on macOS to inspect the master, all ten ICNS renditions, seven ICO sizes and four desktop PNGs. The check reads the files without rebuilding the icons. At 128 pixels and above it samples the six corners and six side midpoints of the white opening to detect shifted or missing folds. Smaller renditions must preserve the white center, six blue-violet arms and transparent outside corners. Other platforms check the largest Mac rendition alongside the Windows and Linux sizes.

## Desktop sizes

![AirEdit at 48 pixels](airedit-48.png) ![AirEdit at 64 pixels](airedit-64.png) ![AirEdit at 128 pixels](airedit-128.png) ![AirEdit at 256 pixels](airedit-256.png)

The desktop preview uses the same 64 px artwork at 32 points. [macOS icon](AirEdit.icns) · [Windows icon](AirEdit.ico)

## Center refinement prompt

Use case: precise-object-edit
Asset type: polished desktop application icon.
Edit the attached single square app icon. Preserve the same white paper rounded square tile, blue, violet and indigo interwoven ribbon asterisk, sizes, orientation, center point, six outer tips, and transparent exterior. Refine just the center and its immediate folds. Make a pristine centered REGULAR HEXAGON opening with six perfectly straight equal-length edges and crisp vertices, a vertex pointing straight up. Widen this small opening slightly for clarity at 32px. The center is a clean bright WHITE area of the tile visible through the hole with a subtle even inner shadow. Where the six colored ribbon arms meet this opening, make six geometrically aligned crisp folded seams, one per side, neat bevels. Eliminate the crooked notches and lopsided angles around the current hole, smooth the paper folds with continuous straight crease lines, no fraying or gap. Preserve the rich saturated original blue, deep indigo, violet, soft dimensional shadows and subtle matte paper texture. Do not change the silhouette of the asterisk, no rotations, strokes, extra pieces, text, embossing, or redesign. Center the white rounded square on a square transparent PNG, about 9% transparent padding each side. No external shadow, no background, no noise around tile.
