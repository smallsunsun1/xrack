"""Import the video fixture into the XCTest runner's Photos library."""

import json
import os
import subprocess
from pathlib import Path
from tempfile import TemporaryDirectory
from time import monotonic, sleep


def main() -> None:
    fixture: Path = Path(__file__).parents[2] / "crates/xrack-media/tests/hevc-hlg.mov"
    device: str = os.environ["SIMULATOR_UDID"]
    catalog: dict[str, list[dict[str, str]]] = json.loads(
        subprocess.check_output(["xcrun", "simctl", "list", "devices", "--json"])
    )["devices"]
    device_path: Path = Path(
        next(
            entry["dataPath"]
            for runtime in catalog.values()
            for entry in runtime
            if entry["udid"] == device
        )
    )
    expected: bytes = fixture.read_bytes()
    with TemporaryDirectory() as directory:
        source = Path(directory) / fixture.name
        source.write_bytes(expected)
        command = ["xcrun", "simctl", "addmedia", device, str(source)]
        for attempt in range(6):
            result = subprocess.run(
                command, capture_output=True, text=True, check=False
            )
            if result.returncode == 0:
                break
            if "3301" not in result.stderr or attempt == 5:
                raise RuntimeError(result.stderr.rstrip())
            sleep(1.0)

    deadline: float = monotonic() + 18
    while monotonic() < deadline:
        for movie in device_path.glob("Media/DCIM/*/*"):
            if (
                movie.suffix.lower() in {".mov", ".mp4"}
                and movie.stat().st_size == len(expected)
                and movie.read_bytes() == expected
            ):
                print(f"Imported {fixture.name} into simulator {device}", flush=True)
                return
        sleep(0.3)
    raise RuntimeError(
        "The test video did not appear in the simulator's Photos library."
    )


if __name__ == "__main__":
    main()
