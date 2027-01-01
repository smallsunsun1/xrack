---
name: xrack-language-lsp
description: Keep the compiler, VS Code syntax highlighting and .xr language server aligned when changing XRack syntax, built-in functions and values, types or public control APIs.
---

# XRack language and LSP

- Trace parsing, source locations, name resolution and type checking through `grammar/Xrack.g4`, `xrack-parser`, `xrack-syntax` and `xrack-ir`. After changing the grammar, regenerate the parser with Bazel and use actual parser results to update diagnostic snapshots.
- Keep reusable built-in names, argument constraints, return types and documentation in shared definitions such as `crates/xrack-syntax/src/builtins/mod.rs`. Use qualified names for ordinary built-ins and reserve `@` for dedicated syntax. Preserve resolution priority for user-defined receivers with the same name. Use the shared catalog for completion, hover and signature help.
- Check `crates/xrack-lsp/src` and `crates/xrack-lsp/vscode/syntaxes/xrack.tmLanguage.json`. Cover affected diagnostics, highlighting, formatting, definitions, references and rename. Prefer compiler semantics for complete source. Retain tolerant lookup for partial edits. Test unsaved VS Code buffers taking precedence across files.
- Add observable checks under `crates/xrack-lsp/src/tests/mod.rs` and its test modules for complete and partially typed source. Run parser tests for new syntax. If it lowers to new IR, compare interpreted and AOT results. See [XRack component parity](../xrack-component-parity/SKILL.md) for control changes.

```sh
bazel test //crates/xrack-parser:parser_test //crates/xrack-lsp:xrack_lsp_test
```
