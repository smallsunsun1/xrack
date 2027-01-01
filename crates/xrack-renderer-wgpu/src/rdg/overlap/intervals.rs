//! Each interval starts after all the previous interval's primary
//! consumers. Recording is fallible and completes for the entire graph
//! before any command buffer can reach a queue.
use super::*;

pub(super) struct Interval {
    #[cfg(all(
        target_arch = "x86_64",
        any(target_os = "windows", target_os = "linux")
    ))]
    pub images: image::Images,
    #[cfg(all(
        target_arch = "x86_64",
        any(target_os = "windows", target_os = "linux")
    ))]
    pub checks: Option<lanes::ArgumentChecks>,
    pub region: schedule::Fork,
    pub range: Range<usize>,
    pub cut: usize,
    pub producers: Vec<Prepared>,
    pub mapping: Vec<usize>,
    #[cfg(all(
        target_arch = "x86_64",
        any(target_os = "windows", target_os = "linux")
    ))]
    pub slots: lanes::Slots,
    #[cfg(all(
        target_arch = "x86_64",
        any(target_os = "windows", target_os = "linux")
    ))]
    pub private: BTreeMap<schedule::ViewKey, Physical>,
}

pub(super) struct Packet {
    pub first: heap::Commands,
    pub primary: Option<mpsc::Receiver<Option<Vec<u64>>>>,
    #[cfg(all(
        target_arch = "x86_64",
        any(target_os = "windows", target_os = "linux")
    ))]
    pub prelude: Vec<heap::Commands>,
    #[cfg(all(
        target_arch = "x86_64",
        any(target_os = "windows", target_os = "linux")
    ))]
    pub joins: Vec<Join>,
}
/// Shared state for all command ranges in one submission. Both the
/// worker pool and the caller use the same timing offsets and join rules.
#[derive(Clone, Copy)]
pub(super) struct Recording<'a> {
    pub arena: &'a Arena,
    pub timeline: Option<&'a std::sync::Arc<heap::Ownership>>,
    pub draws: &'a BTreeMap<usize, direct::Draw>,
    pub transfers: &'a BTreeMap<usize, pixels::Copy>,
    pub split: bool,
    pub allow_direct: bool,
    pub separate: bool,
    pub queries: Option<&'a crate::viewport_gpu_timing::QueryPages>,
    pub offsets: &'a [usize],
    pub stamps: commands::Stamps<'a>,
}
impl Interval {
    pub fn image_edges(&self) -> &[(usize, usize, usize, bool, bool)] {
        #[cfg(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        ))]
        {
            &self.images.edges
        }
        #[cfg(not(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        )))]
        {
            &[]
        }
    }
    pub fn pairs(&self) -> usize {
        if self.producers.is_empty() {
            1
        } else if self.region.seeded() {
            3
        } else {
            2
        }
    }
    pub fn record(
        &self,
        frame: Recording<'_>,
        index: usize,
        window: impl FnOnce(&mut heap::Encoder<'_>) -> Result<bool, String>,
        mut record: impl FnMut(
            &Scheduled,
            Bindings<'_>,
            &mut wgpu::CommandEncoder,
        ) -> Result<(), String>,
    ) -> Result<Packet, String> {
        let Recording {
            arena,
            timeline,
            draws,
            transfers,
            split,
            allow_direct,
            separate: _separate,
            queries,
            offsets,
            stamps,
        } = frame;
        let base = offsets[index];
        let resolve = index + 1 == offsets.len();
        let d = &arena.device;
        let mut first = heap::Encoder::new(d, timeline);
        let seeded = self.region.seeded();
        let primary_only = self.producers.is_empty();
        let offset = if seeded { 2 } else { 0 };
        let stamp = |enc: &mut wgpu::CommandEncoder, i: usize| {
            if let Some(q) = queries.as_ref() {
                if !primary_only {
                    q.stamp(enc, base + i + offset);
                } else if matches!(i, 0 | 3) {
                    q.stamp(enc, base + usize::from(i == 3));
                }
            }
        };
        #[cfg(all(
            target_arch = "x86_64",
            any(target_os = "windows", target_os = "linux")
        ))]
        let mut prelude = Vec::new();
        if seeded {
            if let Some(q) = queries.as_ref() {
                q.stamp(&mut first, base);
            }
            let stop = if split {
                self.region.start - self.region.image_sources.len()
            } else {
                self.region.start
            };
            first.record(arena, self.range.start..stop, &mut record)?;
            #[cfg(all(
                target_arch = "x86_64",
                any(target_os = "windows", target_os = "linux")
            ))]
            if split {
                prelude.push(first.finish());
                first = heap::Encoder::new(d, timeline);
                lanes::upload(
                    &mut first,
                    arena,
                    &self.private,
                    &self.region,
                    transfers,
                    stamps,
                )?;
                if !self.region.indirect.is_empty() {
                    self.checks
                        .as_ref()
                        .ok_or("missing indirect validation")?
                        .record(&mut first);
                }
            }
            if let Some(q) = queries.as_ref() {
                q.stamp(&mut first, base + 1);
            }
            #[cfg(all(
                target_arch = "x86_64",
                any(target_os = "windows", target_os = "linux")
            ))]
            if split {
                prelude.push(first.finish());
                first = heap::Encoder::new(d, timeline);
            }
        }
        stamp(&mut first, 0);
        if !split {
            for (i, p) in self.producers.iter().enumerate() {
                if p.pipeline.is_some() {
                    stamps.record(p.pass, &mut first, |enc| {
                        p.record(arena, enc, "RDG serial producer")
                    })?;
                } else {
                    let pos = self.region.start + i;
                    first.record(arena, pos..pos + 1, &mut record)?;
                }
            }
        }
        if !split {
            stamp(&mut first, 1);
        }
        if !window(&mut first)? {
            first.record(arena, self.region.end..self.cut, &mut record)?;
        }
        stamp(&mut first, if split { 1 } else { 2 });
        let direct = split && !self.region.direct.is_empty();
        let direct = direct && allow_direct;
        if split {
            #[cfg(all(
                target_arch = "x86_64",
                any(target_os = "windows", target_os = "linux")
            ))]
            {
                let passes = &arena.plan().passes;
                let prefix = first.finish();
                let mut groups = Vec::with_capacity(self.region.joins.len());
                let mut primary = None;
                for (i, (start, indices)) in self.region.joins.iter().enumerate() {
                    let end = self.region.joins.get(i + 1).map_or(self.range.end, |v| v.0);
                    let mut tail = heap::Encoder::new(d, timeline);
                    for &slot in indices {
                        for &id in self.region.publish.get(&slot).into_iter().flatten() {
                            if direct && self.region.direct.contains_key(&id) {
                                continue;
                            }
                            match self.private.get(&id).ok_or("missing native result")? {
                                Physical::Buffer(b) => tail.copy_buffer_to_buffer(
                                    b,
                                    0,
                                    arena.buffer(id.resource)?,
                                    arena.offset(id.resource) + self.region.slices[&id].span.start,
                                    b.size(),
                                ),
                                Physical::Texture(t) => {
                                    let dst = arena.texture(id.resource)?;
                                    tail.copy_texture_to_texture(
                                        t.as_image_copy(),
                                        lanes::plane(dst, &self.region, id),
                                        t.size(),
                                    );
                                }
                            }
                        }
                    }
                    let last = i + 1 == self.region.joins.len();
                    if last {
                        stamp(&mut tail, 2);
                    }
                    let mut next = *start;
                    let mut buffers = Vec::with_capacity(2);
                    if direct {
                        for (pos, p) in passes.iter().enumerate().take(end).skip(*start) {
                            let draw = draws.get(&p.index).filter(|d| d.reads_private());
                            let copy = transfers.get(&p.index).filter(|c| {
                                c.to_image
                                    && self
                                        .region
                                        .direct
                                        .contains_key(&schedule::ViewKey::base(c.buffer))
                            });
                            if draw.is_none() && copy.is_none() {
                                continue;
                            }
                            if next < pos {
                                // A user callback can retain its encoder. Flush private
                                // commands on both sides of every untrusted interval.
                                buffers.push(tail.finish());
                                let mut ordinary = heap::Encoder::new(d, timeline);
                                ordinary.record(arena, next..pos, &mut record)?;
                                buffers.push(ordinary.finish());
                                tail = heap::Encoder::new(d, timeline);
                            }
                            tail.before(arena, pos)?;
                            if let Some(draw) = draw {
                                stamps.record(p.index, &mut tail, |enc| draw.record(enc, true))?;
                            } else if let Some(copy) = copy {
                                let source = self
                                    .private
                                    .get(&schedule::ViewKey::base(copy.buffer))
                                    .ok_or("missing native image source")?;
                                stamps.record(p.index, &mut tail, |enc| {
                                    copy.record(arena, enc, Some(source.buffer()?))
                                })?;
                            }
                            tail.after(arena, pos)?;
                            next = pos + 1;
                        }
                    }
                    if next < end {
                        buffers.push(tail.finish());
                        tail = heap::Encoder::new(d, timeline);
                        tail.record(arena, next..end, &mut record)?;
                    }
                    if last {
                        stamp(&mut tail, 3);
                        if resolve {
                            primary = queries.map(|q| q.finish(&mut tail));
                        }
                    }
                    buffers.push(tail.finish());
                    groups.push(Join {
                        slots: indices.clone(),
                        #[cfg(test)]
                        separate: _separate,
                        buffers,
                    });
                }

                Ok(Packet {
                    first: prefix,
                    primary,
                    prelude,
                    joins: groups,
                })
            }
            #[cfg(not(all(
                target_arch = "x86_64",
                any(target_os = "windows", target_os = "linux")
            )))]
            {
                let _ = (draws, transfers, direct);
                Err("unexpected native submission".into())
            }
        } else {
            first.record(arena, self.cut..self.range.end, &mut record)?;
            stamp(&mut first, 3);
            let primary = if resolve {
                queries.map(|q| q.finish(&mut first))
            } else {
                None
            };
            Ok(Packet {
                first: first.finish(),
                primary,
                #[cfg(all(
                    target_arch = "x86_64",
                    any(target_os = "windows", target_os = "linux")
                ))]
                prelude: Vec::new(),
                #[cfg(all(
                    target_arch = "x86_64",
                    any(target_os = "windows", target_os = "linux")
                ))]
                joins: Vec::new(),
            })
        }
    }
}
