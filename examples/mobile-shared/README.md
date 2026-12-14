# Shared mobile screens

[consumer.xr](consumer.xr) defines screens used by several standalone Rust examples and the [native SDK tests](../../tests/mobile/README.md). The standalone examples use `//examples/mobile-shared:consumer_aot`. The SDK tests also compile the same file into MLIR and compare its behavior with the Rust version.

Place screens owned by a single example next to its app. Keep test-only inputs in [tests/mobile/fixtures](../../tests/mobile/fixtures).
