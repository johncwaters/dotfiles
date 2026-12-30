---
name: printing-3d
description: "Plans and improves physical 3D prints from model discovery to verified files. Use for 3D printing, printable STL or 3MF parts, resin or FDM slicing, 3D print failures, and fit or support changes on an active 3D print job. Excludes paper printing and screen-only 3D art."
---

# 3D printing

Start at the requested stage. Carry the job forward across turns, including short feedback like “less sharp” or “give me the final files”. Keep a search, critique or settings question as narrow as requested. For a full build, do the modeling, checks and packaging that the available tools support.

## Plan the job

Read prior decisions, photos, source files, profiles and failed prints first. Identify the exact printer variant from its label, process, material formulation and color, target size in mm, quantity and how the part will be handled. Check available CAD, mesh, slicer and inspection tools. Use Nurb when requested or already in the project. Verify the installed tools can actually import and export the needed formats.

Pick observable acceptance tests before editing. Examples include matching a silhouette at tabletop size, standing flat, seating without precise alignment, releasing with one hand or surviving a load. Plan a small trial around the hardest failure. Distinguish measured constraints, sourced dimensions and estimates. Resolve missing facts from authoritative sources, then ask only for decisions or measurements that materially change the result. An unknown machine profile still permits geometry work.

## Follow the part

Read the relevant subskills as needed. Keep one working inventory of approved revisions, dimensions, source rights, quantities, material, settings and trial results so a change reaches every affected output.

- [Discovery and refinement](subskills/models.md) for finding references, matching an original, designing and comparing real geometry.
- [Fit and handling](subskills/fit.md) for interlocks, tolerances, accessible placement, flat contacts and calibration samples.
- [Resin printing](subskills/resin.md) for SLA, MSLA and DLP orientation, exposure, drainage and decoded layers.
- [Filament printing](subskills/filament.md) for FDM or FFF strength, extrusion, adhesion and toolpaths.
- [Diagnosis](subskills/diagnosis.md) for a failed trial, a poor fit or a change that affects earlier approvals.
- [Verification and delivery](subskills/delivery.md) for trial plates, repeat runs, instructions and downloads.

For other processes, use the machine or service's design guide and acceptance checks. Keep the editable source, clean part in use orientation, supported print geometry and machine job distinct. Return to the earliest affected stage after a revision.

## Scripts

- `scripts/check-stl.py`: Check exported millimeter STLs before slicing and after a rebuild. From the skill directory run `uv run scripts/check-stl.py --flat "part.stl"` with the actual file path. For a plate of five independent single-shell parts use `--shells 5`. Omit `--flat` for parts without a flat base. Compare bounds and contact areas with the design. These checks cover closed independent shells and exact Z = 0 faces. Check intersections, stability and fit separately.

## Check

Show the actual output at the point a choice matters. Keep the handoff short. A request for printable files authorizes preparation. Starting a machine, publishing a model or sending files to another carbon unit requires separate authorization.
