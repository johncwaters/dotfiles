# Filament plates

## Reconcile hardware and design

Confirm the exact machine, bed origin and usable volume, nozzle, extruder, build surface, firmware dialect and filament grade. Start with the matching slicer and material profiles. Check temperatures, flow limits, cooling, retraction and filament preparation against manufacturer guidance and the last successful print.

Use [design guidance](https://help.prusa3d.com/article/modeling-with-3d-printing-in-mind_164135) to compare orientations for load across layers, hole roundness, contact surface and bridge length. Favor continuous walls along the load path. Check whether thin walls, embossed marks and small posts actually generate extrusion paths. Change geometry or line strategy when they disappear. Split a part only where the joint can be printed, assembled and loaded reliably.

## Preview the job

- Choose walls, solid layers, layer height and infill for the load, finish and extrusion width. Place seams away from sliding faces. Compare chamfers, a different orientation and removable supports for overhangs. Verify clearance to remove supports inside slots.
- Inspect first-layer coverage and [elephant foot](https://help.prusa3d.com/article/elephant-foot-compensation_114487) on mating edges. Include brims, purge features, clips, travel and the toolhead envelope in bed checks. Validate sequential-print clearance at every height if used.
- Slice clean geometry with trusted local machine settings. Inspect imported project settings and custom commands. Review the exported toolpath for startup and end moves, homing, heater targets, extruder selection, order, travel collisions, floating paths and missing details. Confirm the machine accepts the exact job format.
- Trial the real interface and weakest feature. Measure after cooling and support removal. For a batch, check curling, cooling time and stringing across parts. Confirm the final layout repeats the tested orientation and profile.
