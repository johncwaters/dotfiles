# Diagnose and improve

Keep the last good revision. Identify the earliest point a defect is visible by comparing the reference, clean export, supported plate, decoded job and finished specimen. Map a failure photo back to the bed position, orientation and layer. Ask for a photo with a scale or a measurement only when it distinguishes plausible causes.

| Observation | Discriminating check |
| --- | --- |
| A carrier deck or other feature looks wrong | Compare the raw download with the correct variant, then inspect sections after scaling, repair and simplification. Restore the first lost feature. |
| A tip vanishes | Find its first layer. Missing in the slice suggests sampling, wall width or scale. Present but unsupported suggests orientation or contact placement. |
| Resin stays on the film or parts pull off supports | Identify whether the raft, tips or model failed first. Follow the machine's failed-print cleanup procedure before a retry. Check leveling, film, calibration, support load and suction at that layer. |
| A filament part lifts or splits | Compare first-layer contact and corner lift with a fracture along layer lines. Check the surface, temperature, cooling, orientation and load path. |
| Pieces fit in CAD but bind in use | Measure both finished parts in two axes and at several heights. Isolate base flare, exposure or flow bias, warp, paint and scars before changing a local clearance. |
| Fit works only at one angle | Sweep the actual solids through rotation. Compare a self-centering interface and a revised foot against widening the whole recess. |
| A full plate fails after a good trial | Diff revisions, transforms, support attachments, settings and decoded layers. Compare peak resin peel area or filament travel and cooling with the small job. |

Change one cause at a time. Propose the smallest discriminating reprint and a measurable pass condition. If a physical measurement is missing, label the hypothesis and offer a bounded test. Keep the passing design as a control. A local correction should preserve the prior silhouette, strength, compatibility and quantities. Regenerate and check every affected derivative, including already prepared production jobs and the copy in the download.
