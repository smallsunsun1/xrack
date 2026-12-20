"""Optional final-link settings shared by Studio and its desktop tests."""

def studio_link_flags():
    """Discard local symbols while linking, avoiding a second Mach-O copy."""
    return select({
        Label("//crates/xrack-game-editor:compact_macos"): [
            "-Cstrip=none",
            "-Clink-arg=-Wl,-x",
            "-Clink-arg=-Wl,-no_exported_symbols",
        ],
        "//conditions:default": [],
    })
