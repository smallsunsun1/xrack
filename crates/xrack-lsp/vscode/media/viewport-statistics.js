// Shared by preview and attached-window webviews.
globalThis.formatViewportStatistics = function (report, viewportPath) {
    if (!report) return 'No 3D viewport work in this frame';
    const includes = view => !viewportPath || (viewportPath.length === view.path.length
        && viewportPath.every((value, index) => view.path[index] === value));
    const nameOf = view => view.id || ('SceneView3D ' + view.path.join('.')).trimEnd();
    const work = {
        inline: 'Inline', offscreen: 'Offscreen', retained: 'Reused texture', 'display-only': 'Display only',
    };
    const dimensions = size => size.join(' × ') + ' px';
    const lines = report.views.filter(includes).map(view => {
        const name = nameOf(view);
        const size = 'Output ' + dimensions(view.outputSize)
            + (view.rasterSize ? ' · Raster ' + dimensions(view.rasterSize) + ' · ' + view.samples + '× sampling' : '');
        const drawing = (view.cpuRecordMicros / 1000).toFixed(2) + ' ms CPU recording'
            + ' · ' + view.meshDraws + ' mesh color draws · ' + view.meshVertices + ' vertex references';
        const commands = Number.isFinite(view.drawCalls)
            ? view.drawCalls.toLocaleString() + ' draw calls · '
                + view.drawVertexReferences.toLocaleString() + ' vertex/index references\n'
                + view.renderPasses + ' render passes · '
                + view.computePasses + ' compute passes · ' + view.computeDispatches + ' dispatches'
                + (view.commandsComplete === false ? ' · Native commands may be missing' : '')
            : '';
        const passes = (view.commandPasses ?? []).map(pass => {
            const work = pass.kind === 'compute'
                ? pass.computeDispatches.toLocaleString() + ' dispatches'
                : pass.drawCalls.toLocaleString() + ' draws · '
                    + pass.drawVertexReferences.toLocaleString() + ' vertex/index references';
            return pass.name + ' · ' + pass.count.toLocaleString() + '× ' + pass.kind + ' · ' + work
                + (pass.complete === false ? ' · Native commands may be missing' : '');
        });
        if (view.commandPassesTruncated) passes.push('Showing the first 128 distinct pass groups');
        const workCounts = [
            [view.spriteDraws, 'sprite draws'],
            [view.shadowPasses, 'shadow passes'],
            [view.reflectionFaces, 'reflection faces'],
            [view.capturePasses, 'capture passes'],
            [view.depthPrepassDraws, 'depth prepass draws'],
            [view.blendedResolves, 'weighted resolves'],
            [view.linkedResolves, 'linked resolves'],
            [view.meshUploadBytes, 'mesh upload bytes'],
            [view.linkedWorkingBytes, 'linked bytes'],
        ].filter(([count]) => count > 0).map(([count, label]) => count.toLocaleString() + ' ' + label);
        const particles = view.particles;
        const particleWork = particles
            ? 'Particles · ' + particles.candidates.toLocaleString() + ' / '
                + particles.budget.toLocaleString() + ' candidates'
                + ' · ' + particles.submitted.toLocaleString() + ' submitted'
                + ' · ' + (particles.cpuPrepareMicros / 1000).toFixed(2) + ' ms CPU preparation'
            : '';
        const emitters = (particles?.emitters ?? []).map((emitter, index) =>
            (emitter.id || 'Emitter ' + (index + 1)) + ' · ' + emitter.candidates.toLocaleString()
            + ' / ' + emitter.limit.toLocaleString() + ' candidates');
        const assets = view.assets;
        const meshUses = (assets?.meshes ?? []).map(mesh =>
            mesh.label + ' · ' + mesh.draws.toLocaleString() + ' draws · '
            + mesh.vertexBytes.toLocaleString() + ' B vertices · ' + mesh.indexBytes.toLocaleString() + ' B indices');
        const textureUses = (assets?.textures ?? []).map(texture =>
            texture.format + ' · ' + texture.extent.join(' × ') + ' · ' + texture.mipLevels + ' mip levels · '
            + texture.bytes.toLocaleString() + ' B · ' + texture.bindings.toLocaleString() + ' bindings');
        const assetDetails = [
            meshUses.length && ['Drawn meshes', ...meshUses].join('\n'),
            textureUses.length && ['Material texture bindings', ...textureUses].join('\n'),
            assets?.truncated && 'Showing up to 128 mesh and 128 texture allocations',
        ].filter(Boolean).join('\n');
        return [name + ' · ' + (work[view.work] ?? view.work), size, commands, ...passes, drawing,
            assetDetails, particleWork,
            ...emitters, workCounts.join(' · ')]
            .filter(Boolean).join('\n');
    });
    if (lines.length) lines.unshift((viewportPath ? 'Selected viewport · ' : '') + 'CPU recording · frame ' + report.frame);
    else lines.push('No 3D viewport work in this frame');
    if (report.truncated) lines.push('Showing the first 64 viewport recordings');
    if (report.frameTiming) {
        const timing = (sample, event) => event + ' · frame ' + sample.frame
            + ' · ' + sample.framesPerSecond + '/s'
            + (sample.intervalMicros == null ? '' : ' · ' + (sample.intervalMicros / 1000).toFixed(2)
                + ' ms interval · ' + (sample.maxIntervalMicros / 1000).toFixed(2) + ' ms max')
            + (sample.truncated ? ' · Limited history' : '');
        const cadence = [timing(report.frameTiming.submitted, 'Submitted frames')];
        if (report.frameTiming.presented) {
            cadence.push(timing(report.frameTiming.presented, 'Presented frames'));
        }
        lines.push(cadence.join('\n'));
    }
    if (report.resources) {
        const resource = report.resources;
        const bytes = number => number.toLocaleString() + ' B';
        const cache = [
            '3D resource caches · frame ' + resource.frame + ' · ' + resource.graphicsBackend,
            'Meshes · ' + resource.meshBuffers + ' buffers · ' + bytes(resource.meshBytes),
            'Textures · ' + resource.textures + ' textures · ' + bytes(resource.textureBytes),
            'Packed maps · ' + bytes(resource.packedTextureBytes)
                + ' · Retained views · ' + bytes(resource.viewportCacheBytes),
            'Cached pipelines · ' + resource.sceneDrawPipelines + ' scene draw · '
                + resource.effectPipelines + ' effect · ' + resource.skyComputePipelines + ' sky compute',
        ];
        const allocator = resource.deviceAllocator;
        cache.push(allocator
            ? 'Device allocator · ' + allocator.allocations.toLocaleString() + ' allocations · '
                + bytes(allocator.allocatedBytes) + ' in use · ' + bytes(allocator.reservedBytes) + ' reserved'
            : 'Device allocator report unavailable');
        lines.push(cache.join('\n'));
    }
    if (report.gpu?.views?.length) {
        const milliseconds = nanos => (nanos / 1_000_000).toFixed(3) + ' ms';
        lines.push('GPU pass times · frame ' + report.gpu.frame);
        for (const view of report.gpu.views.filter(includes)) {
            const total = nameOf(view) + ' · ' + milliseconds(view.gpuNanos) + ' GPU pass sum';
            const passes = view.passes.map(pass => pass.name + ' · ' + pass.count + ' × · ' + milliseconds(pass.gpuNanos));
            lines.push([total, ...passes].join('\n'));
        }
        if (report.gpu.truncated) lines.push('GPU timings cover only part of the frame');
    } else if (!report.gpuTimingSupported) {
        lines.push('GPU timestamps unavailable on this device');
    }
    return lines.join('\n\n');
};
