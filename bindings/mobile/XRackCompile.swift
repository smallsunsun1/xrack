import Foundation
import PackagePlugin

@main
struct XRackCompile: BuildToolPlugin {
    func createBuildCommands(context: PluginContext, target: Target) throws -> [Command] {
        guard target is SourceModuleTarget else { return [] }
        let source = target.directoryURL.appending(path: "UI", directoryHint: .isDirectory)
        return try commands(
            source: source,
            output: context.pluginWorkDirectoryURL,
            compiler: context.tool(named: "xrackc").url
        )
    }

    private func commands(source: URL, output: URL, compiler: URL) throws -> [Command] {
        let entry = source.appending(path: "main.xr")
        guard FileManager.default.fileExists(atPath: entry.path) else {
            throw BuildError(message: "XRackCompile expects UI/main.xr in the target directory")
        }
        let modules = compiler.deletingLastPathComponent().deletingLastPathComponent()
            .appending(path: "share/xrack/ui", directoryHint: .isDirectory)
        var inputs: [URL] = []
        for directory in [source, modules] {
            let entries = FileManager.default.enumerator(at: directory, includingPropertiesForKeys: [.isRegularFileKey])
            while let file = entries?.nextObject() as? URL {
                if try file.resourceValues(forKeys: [.isRegularFileKey]).isRegularFile == true {
                    inputs.append(file)
                }
            }
        }
        let bundle = output.appending(path: "CompiledXRack", directoryHint: .isDirectory)
        let marker = source.appending(path: ".xrack-swift-bindings")
        var arguments = [entry.path, "--emit", "runtime-bundle", "--bundle-root", source.path, "-o", bundle.path]
        var outputs = ["ui.mlir", "ui.json", "XRackResources.bundle"]
        if FileManager.default.fileExists(atPath: marker.path) {
            arguments += ["--mobile-bindings", "swift"]
            outputs.append("XRackUI.swift")
        }
        return [.buildCommand(
            displayName: "Compile XRack UI and resources",
            executable: compiler,
            arguments: arguments,
            inputFiles: inputs.sorted { $0.path < $1.path },
            outputFiles: outputs.map { bundle.appending(path: $0) }
        )]
    }
}

private struct BuildError: LocalizedError {
    let message: String
    var errorDescription: String? { message }
}

#if canImport(XcodeProjectPlugin)
import XcodeProjectPlugin

extension XRackCompile: XcodeBuildToolPlugin {
    func createBuildCommands(context: XcodePluginContext, target: XcodeTarget) throws -> [Command] {
        let entries = target.inputFiles.map(\.url).filter { file in
            file.lastPathComponent == "main.xr" && file.deletingLastPathComponent().lastPathComponent == "UI"
        }
        guard entries.count == 1, let entry = entries.first else {
            throw BuildError(message: "Add one UI/main.xr file to the Xcode target")
        }
        return try commands(
            source: entry.deletingLastPathComponent(),
            output: context.pluginWorkDirectoryURL,
            compiler: context.tool(named: "xrackc").url
        )
    }
}
#endif
