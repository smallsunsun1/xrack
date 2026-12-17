//! Authored particle layers. The GPU scene consumes the emitter parameters
//! and a clock. There is no per-particle ECS entity or CPU integration loop.
use xrack_ecs::{Component, Reflect};

#[derive(Component, Reflect, Clone, Debug, Default, PartialEq, Eq)]
pub struct ParticleEffect {
    #[inspect(label = "发射层")]
    pub layers: Vec<Emitter>,
}

#[derive(Reflect, Clone, Debug, PartialEq, Eq)]
pub struct Emitter {
    #[inspect(label = "启用")]
    pub enabled: bool,
    #[inspect(label = "每秒发射", min = 0, max = 500)]
    pub rate: i32,
    #[inspect(label = "爆发数量", min = 0, max = 512)]
    pub burst: i32,
    #[inspect(label = "延时 ms", min = 0, max = 10000)]
    pub delay: i32,
    #[inspect(label = "寿命 ms", min = 50, max = 8000)]
    pub lifetime: i32,
    #[inspect(label = "起始尺寸 cm", min = 1, max = 300)]
    pub size: i32,
    #[inspect(label = "结束尺寸 cm", min = 0, max = 300)]
    pub end_size: i32,
    #[inspect(label="向上速度 cm/s",min=-2000,max=2000)]
    pub lift: i32,
    #[inspect(label = "扩散 cm/s", min = 0, max = 1500)]
    pub spread: i32,
    #[inspect(label="重力 cm/s²",min=-3000,max=3000)]
    pub gravity: i32,
    #[inspect(label = "强度 %", min = 0, max = 800)]
    pub intensity: i32,
    #[inspect(label = "拖尾段数", min = 0, max = 24)]
    pub trail: i32,
    #[inspect(label = "随机种子", min = 1, max = 65535)]
    pub seed: i32,
    #[inspect(label = "颜色")]
    pub rgba: [u8; 4],
    #[inspect(label = "偏移 cm")]
    pub offset: [i32; 3],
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
        }
    }
}

impl ParticleEffect {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.layers.len() > 8 {
            return Err("每个对象最多 8 个发射层");
        }
        for layer in &self.layers {
            if layer.offset.iter().any(|v| v.unsigned_abs() > 100000) {
                return Err("粒子偏移过大");
            }
            if layer.capacity() > 4096 {
                return Err("发射层粒子数量过多，请降低速率、爆发数量或寿命");
            }
        }
        Ok(())
    }
    pub fn budget(&self) -> (usize, usize) {
        self.layers
            .iter()
            .filter(|l| l.enabled)
            .fold((0, 0), |(layers, count), l| {
                (layers + 1, count + l.capacity())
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
