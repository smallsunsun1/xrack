"""Make physical side-by-side copies so current_exe points at the staged DLLs."""

import shutil
import sys
from pathlib import Path


def main() -> None:
    args = iter(sys.argv[1:])
    for source, target in zip(args, args, strict=True):
        dest = Path(target)
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(source, dest)


if __name__ == "__main__":
    main()
