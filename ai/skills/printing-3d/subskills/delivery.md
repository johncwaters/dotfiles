# Trial and production delivery

## Audit the run

1. Confirm revision, scales, quantities, contact geometry and independent components against the approved inventory. Review the actual part, supported plate and final preview side by side. Compare the supported geometry against the clean part transformed into print pose. Check for lost features as well as extra material.
2. Include each high-risk interface and a fragile representative in the smallest useful trial. Use the intended production settings. Define what to measure after finishing and what counts as passing. A large layout changes print forces or cooling, so inspect each job independently.
3. Reconcile quantities per design as copies per run times runs, summed across plates. Include spares and trial pieces only when requested. For example, two runs of 28 singles plus one run of seven fives give 63 physical chips. Distinguish a sample of each design from a full requested inventory. Keep a unique part off repeated jobs if only one is wanted.
4. Reopen the exported machine files using the process checks. Read estimates from the final jobs. Multiply time and material by runs, include supports, and separate handling, finishing and losses. Resin consumed differs from the vat fill requirement.

## Send what the device can use

- Default to a small trial bundle first. When requested, prepare a separate production bundle conditional on the trial passing. If settings or geometry change, regenerate the affected jobs before recommending production.
- Give the machine files short, unambiguous names accepted by its firmware. Include a short readable guide with exact printer and material, settings assumptions, files, repeats, preview, removable supports, transfer steps, safe finishing and physical checks. Label render colors separately from material colors. For a phone prefer a single-page PDF and ZIP.
- Keep reusable sources, credits, clean models, supported singles, plates and editable slicer projects in a separate kit when appropriate. Preserve originals. Flag any missing native file, incompatible machine target or unverified conversion.
- Test archive integrity, extract to a clean directory and compare each payload byte-for-byte with its verified source. Check for superseded files and open the guide at target size. For downloads, fetch the actual link with the intended access and compare the result too. Use an attachment or authorized private channel that works on the receiving device. A desktop path or localhost link only works on its host. State access requirements and expiry.
- Lead with the requested file. Distinguish modeled, sliced, digitally checked and physically tested. Say exactly which checks ran and what still needs confirmation. When blocked on a printer-specific setting, supply the usable model and precise remaining step.
