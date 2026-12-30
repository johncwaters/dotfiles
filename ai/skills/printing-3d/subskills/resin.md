# Resin plates

## Establish the profile

Match printer variant, firmware and accepted file version to the manufacturer manual. Check the exact resin label, color, condition, temperature, layer height and printer UV power against the resin maker's table and a known-good calibration. Record the profile source. Resolve conflicting tables with the specific material data and a small exposure test. Keep uncertain settings provisional and deliver supported geometry if machine compatibility is unresolved.

For example, the [Anycubic Standard Resin table](https://store.anycubic.com/products/colored-uv-resin) gives the Photon Mono 4K at 0.05 mm a starting point of 2 s normal exposure, four 40 s bottom layers, 0.5 s light-off and 6 mm lift at 4 mm/s up and 6 mm/s down. Recheck for the bottle in hand. Verify the printer-side power separately. A wavelength, color or bundle title alone leaves the formulation uncertain.

## Orient and support

- Use [orientation guidance](https://help.prusa3d.com/article/object-orientation_1658) and compare layer previews. Tilt broad faces to manage peak cross-section, abrupt area changes, cupping and peel forces. Protect show faces, flat bottoms and fit surfaces. Evaluate direct-on-plate printing against bottom-layer expansion and removal damage.
- Support the earliest points of every island, heavy changes in section and delicate projections. Anchor the load with enough bracing and leave tool access. Check tips for contact and shafts for unintended penetration. A support that tears off a mast defeats its purpose.
- Prefer solid small pieces when hollowing would leave inaccessible resin. For hollow parts, locate drainage and vent paths by the actual build orientation. Check every layer for sealed cups and trapped pockets, including between neighboring features. Verify access for washing, drying and curing inside.
- Arrange including rafts and supports, with plate margins, gaps for removal and distributed load. Compare the complete plate's peak area with the trial. For an already supported layout keep the transforms, scale and raft plane. Disable duplicate supports, automatic rearrangement and extra hollowing.

## Inspect the exported job

Use the manufacturer's slicer or a verified compatible workflow such as [PrusaSlicer with UVtools](https://github.com/sn4k3/UVtools/wiki/Setup-PrusaSlicer). Check the installed CLI help for the actual format. For the Photon Mono 4K verify the PWMA target, 3840 × 2400 pixel grid and orientation. Renaming another job cannot convert it.

Reopen the final bytes. With [UVtools](https://github.com/sn4k3/UVtools), inspect `print-properties`, run the applicable `print-issues` checks and extract layers for comparison. Verify bottom and transition counts, actual first normal layer, exposure, delays, lift and retract, resolution, mirror, layer count, bounds, time and volume. Convert mm/s to mm/min by multiplying by 60 when comparing tools.

Inspect first contacts, raft transitions, thin features, holes, maximum area and final layers. Scan for islands, empty layers, overhangs, edge pixels, traps and suction cups. Locate each finding in the source model. Even a few pixels can be a critical tip. Fix placement, orientation, geometry or supports and re-slice. For a lossless conversion compare every decoded mask in order with the approved slice, accounting for coordinate conventions. Investigate any difference. Document intentional raster changes and recheck the result. A clean report leaves physical adhesion, cure and fit to the trial.

## Handling

Follow the resin and wash solvent safety data sheets, printer manual and [NIOSH guidance](https://www.cdc.gov/niosh/media/pdfs/2025/01/Safe-3D-Printing.pdf). Include ventilation, compatible protective gloves, eye protection, vat and film inspection, cover, safe washing, drying and full post-cure. Brace thin features and clip supports individually at the material maker's recommended stage. Keep contaminated liquid out of drains and follow local disposal rules.
