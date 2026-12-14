# Example asset packs

Large demo binaries live in versioned [xrack-assets releases](https://github.com/smallsunsun1/xrack-assets/releases). Each example pins its own ZIP and SHA-256 in [MODULE.bazel](../../MODULE.bazel). The repository contains the UI, host code, editable artwork, provenance and license notices. The asset repository only needs a README and release attachments.

## Use Ironwood

```sh
bazel run --config=fast-ui //examples/ironwood:play
bazel run --config=fast-ui //examples/ironwood:play_live
bazel run //examples/ironwood:prepare_assets
```

- The AOT and test targets stage the pinned files in Bazel's output tree beside a copy of the UI and its local inputs. This preserves relative URLs, glTF sidecars, sandboxing and split mesh compilation. A normal core build never requests the archive. Wildcard builds that include Ironwood can fetch it.
- The live launcher also prepares local copies and watches the checkout's original `.xr` file. Pass game flags after `--` as usual. An explicit `XRACK_LIVE_FILE` selects a separate source tree with its own assets.
- Run `prepare_assets` for editor preview, direct interpreter use or non-Bazel tooling. It verifies existing files and creates missing ones. It stops on unrecognized content. After changing pack versions, move any mismatched local files aside and run it again. Local binary edits do not change the pinned AOT build.
- The two build modes share the source inventory in [assets/SOURCES.json](../../examples/ironwood/assets/SOURCES.json). The release carries a snapshot of the attribution and license files from packing time. The checkout may have additional local assets.

## Offline builds and mirrors

Once the toolchain and pack have been fetched, use `--repository_disable_download` to check a cached build. To seed a separate machine, provide the [original ZIP](https://github.com/smallsunsun1/xrack-assets/releases/download/ironwood-v1/ironwood-v1.zip) under its published filename in a Bazel distribution directory. Keep the ZIP compressed.

```sh
bazel build --distdir=/path/to/downloads //examples/ironwood:ironwood_ui
bazel test --repository_disable_download //examples/ironwood:asset_licenses_test
```

The archive hash is pinned in the module. Bazel checks the same hash for local distribution files and downloads. An internal mirror can be added to `urls` as long as it supplies identical bytes. A distinct pack should get a new filename, tag and hash.

## Publish a pack

1. Start from a reviewed local asset directory. Record every asset's SHA-256 and origin in `assets/SOURCES.json` with schema 1 and an `assets` object keyed by filename. Provide `CREDITS.md` and include applicable notices under `assets/licenses/`. For the full schema see Ironwood. Review third-party redistribution terms before uploading.
2. Run the packer from the project root. It selects top-level GLB and PNG files by default. For other formats pass the complete list, for example `--extensions .glb .png .ktx2`. The command checks registered hashes, rejects unlisted binaries and writes a new archive in stable order with fixed timestamps. It prints the archive SHA-256. Review the ZIP before publication.
3. Create a release in the asset repository with an unused tag. The commands below illustrate a future version. Never overwrite a published asset or use a floating URL.

```sh
mkdir -p .tools/dist
python3 tools/example_assets/pack.py examples/ironwood .tools/dist/ironwood-v2.zip
unzip -l .tools/dist/ironwood-v2.zip
gh release create ironwood-v2 .tools/dist/ironwood-v2.zip \
  --repo smallsunsun1/xrack-assets --target main --title "Ironwood assets v2" \
  --notes "See CREDITS.md and the license notices in the ZIP."
```

4. After checking the public download, update the URL and SHA-256 in the main repository. Review the example's input list if files were added or removed. Test the pinned build in a checkout without editor copies.
5. To try an unpublished pack locally, extract it outside the source tree, add a `BUILD.bazel` with the same `exports_files` declaration as the module, and pass `--override_repository=ironwood_assets=/absolute/path/to/unpacked` when building. Run the inventory checks before publishing.

## Add a demo

Use the [Ironwood BUILD file](../../examples/ironwood/BUILD.bazel) as the template. Declare an independent `http_archive` with explicit extension patterns and a versioned filename. [example_assets](../../bazel/example_assets.bzl) takes paths relative to the example directory. Keep binary inputs under `assets/`. Supply external meshes and their dependent textures in `meshes`, other downloaded files in `images`, and editable input paths in `local`. Use the returned `src`, `meshes`, `images` and `local` paths for code generation. Attach the matching inputs to tests that load files at runtime.

Register `example_asset_launcher` for local preview and live execution. Ignore only the downloaded formats for that example. Exclude them from source globs so a developer checkout and a clean checkout have identical build inputs. Keep a per-example provenance test, register it in [the CI suites](../../tests/ci_suites.bzl) and cover both generated and interpreted execution.

```sh
bazel test --config=fast-ui //tools/example_assets:pack_test \
  //examples/ironwood:asset_licenses_test //examples/ironwood:simulation_test \
  //examples/ironwood:interaction_test //examples/ironwood:live_test
bazel test --config=fast-ui //examples/ironwood:gpu_test
```
