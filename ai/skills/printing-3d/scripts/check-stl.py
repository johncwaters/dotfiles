# /// script
# requires-python = ">=3.10"
# dependencies = ["numpy", "scipy", "trimesh==5.2.6"]
# ///
"""Read-only checks for independent closed STL shells in millimeters."""

import argparse
from pathlib import Path

import numpy as np
import trimesh


def inspect_stl(path: Path, expected_shells: int, should_check_flat_base: bool) -> None:
    mesh = trimesh.load_mesh(path, file_type="stl", process=False)
    if mesh.is_empty or not np.isfinite(mesh.vertices).all():
        raise ValueError("empty mesh or nonfinite coordinates")
    mesh.merge_vertices()
    if not mesh.nondegenerate_faces().all():
        raise ValueError("degenerate triangles")
    shells = mesh.split(only_watertight=False, repair=False)
    if len(shells) != expected_shells:
        raise ValueError(f"expected {expected_shells} shells, found {len(shells)}")
    print(f"{path}: bounds (mm) {mesh.bounds.tolist()}")
    for number, shell in enumerate(shells, start=1):
        if not shell.is_volume:
            raise ValueError(f"shell {number} is open, misoriented or has invalid volume")
        dimensions = " x ".join(f"{value:.4f}" for value in shell.extents)
        print(f"  shell {number}: {dimensions} mm")
        if should_check_flat_base:
            on_plane = (shell.triangles[:, :, 2] == 0).all(axis=1)
            area = shell.area_faces[on_plane].sum()
            if shell.bounds[0, 2] != 0 or area <= 0:
                raise ValueError(f"shell {number} lacks a flat base at Z = 0")
            print(f"    contact at Z = 0: {area:.4f} mm²")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("files", type=Path, nargs="+")
    parser.add_argument("--shells", type=int, default=1, help="expected shells per STL")
    parser.add_argument("--flat", action="store_true", help="require each shell to rest on faces at Z = 0")
    args = parser.parse_args()
    if args.shells < 1:
        parser.error("--shells must be positive")
    for path in args.files:
        try:
            inspect_stl(path, args.shells, args.flat)
        except (ValueError, OSError) as error:
            parser.exit(1, f"{path}: {error}\n")


if __name__ == "__main__":
    main()
