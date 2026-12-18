//! Authored particle layers. The GPU scene consumes the emitter parameters
//! and a clock. There is no per-particle ECS entity or CPU integration loop.
use xrack_ecs::{Component, Reflect};

#[derive(Component, Reflect, Clone, Debug, Default, PartialEq, Eq)]
pub struct ParticleEffect {
    #[inspect(label = "Emitter")]
    pub layers: Vec<Emitter>,
}

#[derive(Reflect, Clone, Debug, PartialEq, Eq)]
pub struct Emitter {
    #[inspect(label = "Enable")]
    pub enabled: bool,
    #[inspect(label = "Emission rate", min = 0, max = 500)]
    pub rate: i32,
    #[inspect(label = "Burst count", min = 0, max = 512)]
    pub burst: i32,
    #[inspect(label = "Delay ms", min = 0, max = 10000)]
    pub delay: i32,
    #[inspect(label = "Lifetime ms", min = 50, max = 8000)]
    pub lifetime: i32,
    #[inspect(label = "Start size cm", min = 1, max = 300)]
    pub size: i32,
    #[inspect(label = "End size cm", min = 0, max = 300)]
    pub end_size: i32,
    #[inspect(label="Upward speed cm/s",min=-2000,max=2000)]
    pub lift: i32,
    #[inspect(label = "Spread cm/s", min = 0, max = 1500)]
    pub spread: i32,
    #[inspect(label="Gravity cm/s²",min=-3000,max=3000)]
    pub gravity: i32,
    #[inspect(label = "Intensity %", min = 0, max = 800)]
    pub intensity: i32,
    #[inspect(label = "Trail segments", min = 0, max = 24)]
    pub trail: i32,
    #[inspect(label = "Random seed", min = 1, max = 65535)]
    pub seed: i32,
    #[inspect(label = "Color")]
    pub rgba: [u8; 4],
    #[inspect(label = "Offset cm")]
    pub offset: [i32; 3],
    #[inspect(label = "Emitter module")]
    pub modules: Vec<EmitterModule>,
}
impl Default for Emitter {
    fn default() -> Self {
        Self {
            enabled: true,
            rate: 84,
            burst: 0,
            delay: 0,
            lifetime: 1250,
            size: 13,
            end_size: 2,
            lift: 270,
            spread: 90,
            gravity: -340,
            intensity: 185,
            trail: 0,
            seed: 71,
            rgba: [255, 151, 65, 226],
            offset: [0, 0, 0],
            modules: Vec::new(),
        }
    }
}

impl ParticleEffect {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.layers.len() > 8 {
            return Err("Up to 8 emitters per object");
        }
        for layer in &self.layers {
            if layer.offset.iter().any(|v| v.unsigned_abs() > 100000) {
                return Err("Particle offset too large");
            }
            if layer.modules.len() > 12
                || layer
                    .modules
                    .iter()
                    .any(|m| !(-1000..=1000).contains(&m.amount))
            {
                return Err("Particle module count or value out of range");
            }
            if layer.resolved().capacity() > 4096 {
                return Err(
                    "Too many particles in this emitter, reduce the rate, burst count or lifetime",
                );
            }
        }
        Ok(())
    }
    pub fn budget(&self) -> (usize, usize) {
        self.layers
            .iter()
            .filter(|l| l.enabled)
            .fold((0, 0), |(layers, count), l| {
                (layers + 1, count + l.resolved().capacity())
            })
    }
}
impl Emitter {
    pub fn capacity(&self) -> usize {
        ((i64::from(self.rate.max(0)) * i64::from(self.lifetime.max(0)) + 999) / 1000
            + i64::from(self.burst.max(0)))
        .max(1) as usize
    }
    pub fn mist() -> Self {
        Self {
            rate: 36,
            lifetime: 2300,
            lift: 75,
            spread: 44,
            gravity: -18,
            size: 28,
            end_size: 88,
            intensity: 76,
            rgba: [105, 198, 246, 88],
            seed: 37,
            ..Default::default()
        }
    }
    pub fn comet() -> Self {
        Self {
            rate: 15,
            lifetime: 1400,
            lift: 315,
            spread: 125,
            gravity: -440,
            size: 8,
            end_size: 4,
            intensity: 230,
            rgba: [93, 243, 206, 225],
            seed: 211,
            trail: 12,
            ..Default::default()
        }
    }
    pub fn pulse() -> Self {
        Self {
            burst: 100,
            delay: 100,
            rate: 0,
            lifetime: 1350,
            lift: 96,
            spread: 215,
            gravity: -130,
            rgba: [196, 145, 255, 220],
            seed: 491,
            ..Default::default()
        }
    }
}

/// Ordered authoring modules lower to an existing GPU emitter. All quantities
/// are bounded and cannot contain executable code.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
pub enum EmitterOp {
    #[default]
    Rate,
    RateScale,
    Burst,
    Lift,
    Wind,
    Size,
    Glow,
    Gravity,
    Trail,
    Delay,
}
impl EmitterOp {
    pub const ALL: [Self; 10] = [
        Self::Rate,
        Self::RateScale,
        Self::Burst,
        Self::Lift,
        Self::Wind,
        Self::Size,
        Self::Glow,
        Self::Gravity,
        Self::Trail,
        Self::Delay,
    ];
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Reflect)]
pub struct EmitterModule {
    pub enabled: bool,
    pub op: EmitterOp,
    #[inspect(min=-1000,max=1000)]
    pub amount: i32,
}
impl Default for EmitterModule {
    fn default() -> Self {
        Self {
            enabled: true,
            op: EmitterOp::Rate,
            amount: 25,
        }
    }
}
impl Emitter {
    pub fn resolved(&self) -> std::borrow::Cow<'_, Self> {
        if self.modules.is_empty() {
            return std::borrow::Cow::Borrowed(self);
        }
        let mut e = self.clone();
        for m in std::mem::take(&mut e.modules)
            .into_iter()
            .filter(|m| m.enabled)
        {
            use EmitterOp::*;
            let n = m.amount.clamp(-1000, 1000);
            let scale = |v: i32, max: i32| {
                ((i64::from(v) * i64::from(n) / 100).clamp(0, i64::from(max))) as i32
            };
            match m.op {
                Rate => e.rate = e.rate.saturating_add(n).clamp(0, 500),
                RateScale => e.rate = scale(e.rate, 500),
                Burst => e.burst = e.burst.saturating_add(n).clamp(0, 512),
                Lift => e.lift = e.lift.saturating_add(n).clamp(-2000, 2000),
                Wind => e.spread = e.spread.saturating_add(n).clamp(0, 1500),
                Size => {
                    e.size = scale(e.size, 300).max(1);
                    e.end_size = scale(e.end_size, 300);
                }
                Glow => e.intensity = scale(e.intensity, 800),
                Gravity => e.gravity = e.gravity.saturating_add(n).clamp(-3000, 3000),
                Trail => e.trail = n.clamp(0, 24),
                Delay => e.delay = e.delay.saturating_add(n).clamp(0, 10000),
            }
        }
        std::borrow::Cow::Owned(e)
    }
}
#[test]
fn particle_modules_are_ordered_bounded_and_bypassable() {
    let mut e = Emitter::default();
    e.modules.push(EmitterModule::default());
    e.modules.push(EmitterModule {
        op: EmitterOp::RateScale,
        amount: 200,
        enabled: true,
    });
    assert_eq!(e.resolved().rate, 218);
    e.modules.swap(0, 1);
    assert_eq!(e.resolved().rate, 193);
    e.modules[0].enabled = false;
    assert_eq!(e.resolved().rate, 109);
    assert_eq!(e.rate, 84);
    let mut fx = ParticleEffect { layers: vec![e] };
    assert_eq!(fx.budget().1, fx.layers[0].resolved().capacity());
    fx.layers[0].modules.resize(13, EmitterModule::default());
    assert!(fx.validate().is_err());
}
