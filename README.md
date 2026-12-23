# canvas-function-editor

This is the editable Tenko interface for version 2.0.1. The release version comes from manifest.json.
Tenko supplies the shared services and enforces each permission.

## Use this release

The standard interface ships with Tenko. The release includes its standalone WebAssembly component for inspection.
Use the personal build workflow below to change the interface. The evaluator stays in Tenko.

## Make a personal build

1. In Settings → Plugins, open Manage → Source & builds for this version. Choose Download source or Create editable copy.
2. Choose Open source folder. Edit there, or apply your changes from this tag to the matching guest files. Preserve the personal ID, project files and manifest identity Tenko created.
3. Select Build & reload, review access and choose the personal copy. You can switch back to the original while keeping your files.
4. To use Cartographer, choose Customize with Cartographer on the plugin card and review the proposed changes before building.

## Compile this checkout independently

Use Rust 1.89.0, the wasm32-unknown-unknown target and wasm-tools 1.252.0. Run these commands from the project root.

```sh
rustup toolchain install 1.89.0 --profile minimal
rustup target add wasm32-unknown-unknown --toolchain 1.89.0
cargo install wasm-tools --version 1.252.0 --locked
cargo +1.89.0 build --locked --target wasm32-unknown-unknown --target-dir target --release
wasm-tools component new target/wasm32-unknown-unknown/release/tenko_plugin.wasm -o plugin.component.wasm
wasm-tools validate --features component-model plugin.component.wasm
```

A local build has its own identity. Use the personal project workflow to install changes. The official archive is verified against Tenko’s reviewed catalog.
The JSON release asset named by its SHA-256 contains the exact editable project for Tenko. The repository also includes this guide and release metadata.

## Terms

Tenko’s proprietary source terms apply. The source is publicly readable and intended for personal customization in Tenko.
Third-party dependencies retain their respective licenses.
