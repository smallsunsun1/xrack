from pathlib import Path

import xrack


def main() -> None:
    source = Path(__file__).with_name("ui") / "counter.xr"
    ui = xrack.load_file(str(source)).create("Counter")

    def increment() -> None:
        ui.set("count", ui.get("count") + 1)

    ui.on("increment", increment)
    ui.run()


if __name__ == "__main__":
    main()
