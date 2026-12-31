use super::*;

fn upload(d: &w::Device, e: &mut w::CommandEncoder, dst: &w::Buffer, words: &[u32]) {
    if words.is_empty() {
        return;
    }
    let staging = data(d, "Resume effect state", words, Usage::COPY_SRC);
    e.copy_buffer_to_buffer(&staging, 0, dst, 0, staging.size());
}
impl GpuSystem {
    /// Resume the headless baker or debugger state on a fresh GPU. Check the
    /// complete layout before recording the first write. The next route pass
    /// consumes prior-tick signals, including collisions and custom channels.
    pub fn restore(
        &mut self,
        encoder: &mut w::CommandEncoder,
        snapshot: &fx::Snapshot,
    ) -> Result<(), String> {
        let mut state = self.program.instance();
        state.restore(snapshot)?;
        let (scene, fields) = state.environment();
        self.reset(encoder);
        self.live_data.clone_from(state.data_overrides());
        self.set_scene(scene.clone(), fields)?;
        let d = &self.device;
        let mut events = state.stats().words().to_vec();
        for event in state.events() {
            events.extend(event.particle.words());
        }
        upload(d, encoder, &self.events, &events);
        upload(d, encoder, &self.scratch, state.serials());
        upload(
            d,
            encoder,
            &self.particles,
            &state
                .particles()
                .iter()
                .flat_map(|p| p.words())
                .collect::<Vec<_>>(),
        );
        let trails = state
            .history()
            .iter()
            .flat_map(|v| {
                let [x, y, z] = v.position;
                [x, y, z, v.width].map(f32::to_bits)
            })
            .collect::<Vec<_>>();
        upload(d, encoder, &self.trails, &trails);
        if let (Some(field), Some(voxels)) = (self.volume_buffer(), state.flow()) {
            let cells = voxels
                .voxels()
                .iter()
                .flat_map(|v| v.words())
                .collect::<Vec<_>>();
            upload(d, encoder, field, &cells);
        }
        self.values = state.uniforms().to_vec();
        self.admit(state.admitted());
        self.tick = state.tick();
        Ok(())
    }
}
