//! Little-endian, length-prefixed scene records. The wire layout is shared by
//! the cooker and the runtime. No native struct layout or pointer is stored.
use super::{TextureEncoder, bad};
use std::{collections::BTreeMap, io::Result, sync::Arc};
use xrack_runtime::scene3d::{Mesh3D, MeshImage};

pub(super) struct Encoder {
    pub data: Vec<u8>,
    pub encode_image: TextureEncoder,
    pub images: BTreeMap<usize, usize>,
    pub geometry: BTreeMap<usize, usize>,
    pub streams: BTreeMap<usize, usize>,
}

impl Encoder {
    pub fn new(encode_image: TextureEncoder) -> Self {
        Self {
            data: vec![],
            encode_image,
            images: BTreeMap::new(),
            geometry: BTreeMap::new(),
            streams: BTreeMap::new(),
        }
    }
    pub fn field<T: Wire>(&mut self, value: &T) -> Result<()> {
        value.write(self)
    }
    pub fn bytes(&mut self, bytes: &[u8]) -> Result<()> {
        self.field(&bytes.len())?;
        self.data.extend_from_slice(bytes);
        Ok(())
    }
    pub fn text(&mut self, text: &str) -> Result<()> {
        self.bytes(text.as_bytes())
    }
    pub fn list<T: Wire>(&mut self, values: &[T]) -> Result<()> {
        self.field(&values.len())?;
        for item in values {
            self.field(item)?;
        }
        Ok(())
    }
    // A length prefix without materializing a second copy of a vertex array.
    pub fn block(&mut self, emit: impl FnOnce(&mut Vec<u8>)) -> Result<()> {
        let offset = self.data.len();
        self.data.extend_from_slice(&[0; 4]);
        emit(&mut self.data);
        let bytes = u32::try_from(self.data.len() - offset - 4)
            .map_err(|_| bad("oversized geometry stream"))?;
        self.data[offset..offset + 4].copy_from_slice(&bytes.to_le_bytes());
        Ok(())
    }
}

pub(super) struct Decoder<'a> {
    data: &'a [u8],
    pub images: Vec<Arc<MeshImage>>,
    pub geometry: Vec<Mesh3D>,
    pub streams: Vec<(&'a [u8], &'a [u8])>,
    pub depth: u32,
}

impl<'a> Decoder<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            images: vec![],
            geometry: vec![],
            streams: vec![],
            depth: 0,
        }
    }
    pub fn finish(&self) -> Result<()> {
        if self.data.is_empty() {
            Ok(())
        } else {
            Err(bad("trailing asset data"))
        }
    }
    pub fn field<T: Wire>(&mut self) -> Result<T> {
        T::read(self)
    }
    pub fn take(&mut self, len: usize) -> Result<&'a [u8]> {
        let (head, tail) = self
            .data
            .split_at_checked(len)
            .ok_or_else(|| bad("incomplete asset data"))?;
        self.data = tail;
        Ok(head)
    }
    pub fn bytes(&mut self) -> Result<&'a [u8]> {
        let n = self.field()?;
        self.take(n)
    }
    pub fn text(&mut self) -> Result<&'a str> {
        std::str::from_utf8(self.bytes()?).map_err(|_| bad("invalid asset string"))
    }
    pub fn count(&mut self) -> Result<usize> {
        let n: usize = self.field()?;
        if n > self.data.len() {
            return Err(bad("incomplete asset list"));
        }
        Ok(n)
    }
}

pub(super) trait Wire: Sized {
    fn write(&self, w: &mut Encoder) -> Result<()>;
    fn read(r: &mut Decoder<'_>) -> Result<Self>;
}

macro_rules! scalars {
    ($($t:ty),*)=>{$(
        impl Wire for $t{
            fn write(&self,w:&mut Encoder)->Result<()>{
                w.data.extend_from_slice(&self.to_le_bytes());
                Ok(())
            }
            fn read(r:&mut Decoder<'_>)->Result<Self>{
                let bytes=r.take(size_of::<Self>())?.try_into().map_err(|_|bad("missing asset field"))?;
                Ok(Self::from_le_bytes(bytes))
            }
        }
    )*}
}
scalars!(u8, u16, u32, u64, f32, f64);

impl Wire for usize {
    fn write(&self, w: &mut Encoder) -> Result<()> {
        w.field(&u32::try_from(*self).map_err(|_| bad("asset field out of range"))?)
    }
    fn read(r: &mut Decoder<'_>) -> Result<Self> {
        Ok(r.field::<u32>()? as usize)
    }
}
impl Wire for bool {
    fn write(&self, w: &mut Encoder) -> Result<()> {
        w.field(&u8::from(*self))
    }
    fn read(r: &mut Decoder<'_>) -> Result<Self> {
        match r.field::<u8>()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(bad("invalid bool in asset data")),
        }
    }
}
impl Wire for String {
    fn write(&self, w: &mut Encoder) -> Result<()> {
        w.text(self)
    }
    fn read(r: &mut Decoder<'_>) -> Result<Self> {
        Ok(r.text()?.to_owned())
    }
}
impl<T: Wire> Wire for Option<T> {
    fn write(&self, w: &mut Encoder) -> Result<()> {
        w.field(&self.is_some())?;
        if let Some(value) = self {
            w.field(value)?;
        }
        Ok(())
    }
    fn read(r: &mut Decoder<'_>) -> Result<Self> {
        if r.field()? {
            Ok(Some(r.field()?))
        } else {
            Ok(None)
        }
    }
}
impl<T: Wire> Wire for Box<T> {
    fn write(&self, w: &mut Encoder) -> Result<()> {
        w.field(&**self)
    }
    fn read(r: &mut Decoder<'_>) -> Result<Self> {
        Ok(Box::new(r.field()?))
    }
}
impl<T: Wire> Wire for Vec<T> {
    fn write(&self, w: &mut Encoder) -> Result<()> {
        w.list(self)
    }
    fn read(r: &mut Decoder<'_>) -> Result<Self> {
        let count = r.count()?;
        // Avoid an allocation controlled by an unchecked record count.
        let mut values = Vec::with_capacity(count.min(512));
        for _ in 0..count {
            values.push(r.field()?);
        }
        Ok(values)
    }
}
impl<T: Wire> Wire for Arc<[T]> {
    fn write(&self, w: &mut Encoder) -> Result<()> {
        w.list(self)
    }
    fn read(r: &mut Decoder<'_>) -> Result<Self> {
        Ok(r.field::<Vec<T>>()?.into())
    }
}
impl<T: Wire + Default + Copy, const N: usize> Wire for [T; N] {
    fn write(&self, w: &mut Encoder) -> Result<()> {
        for item in self {
            w.field(item)?;
        }
        Ok(())
    }
    fn read(r: &mut Decoder<'_>) -> Result<Self> {
        let mut data = [T::default(); N];
        for v in &mut data {
            *v = r.field()?;
        }
        Ok(data)
    }
}
impl<A: Wire, B: Wire> Wire for (A, B) {
    fn write(&self, w: &mut Encoder) -> Result<()> {
        w.field(&self.0)?;
        w.field(&self.1)
    }
    fn read(r: &mut Decoder<'_>) -> Result<Self> {
        Ok((r.field()?, r.field()?))
    }
}
impl Wire for std::ops::Range<usize> {
    fn write(&self, w: &mut Encoder) -> Result<()> {
        w.field(&self.start)?;
        w.field(&self.end)
    }
    fn read(r: &mut Decoder<'_>) -> Result<Self> {
        Ok(r.field()?..r.field()?)
    }
}

// Declare both directions together. An added field or variant in a scene
// type requires an explicit decision here and a pack version change.
macro_rules! fields {
    ($t:ident { $($f:ident),+ $(,)? } $(without $($skip:ident),+)? ) => {
        impl Wire for $t {
            fn write(&self, w:&mut Encoder)->Result<()>{
                $($(if self.$skip.is_some() {return Err(bad(concat!("cannot cook a runtime binding: ",stringify!($skip))));})+)?
                $(w.field(&self.$f)?;)+
                Ok(())
            }
            fn read(r:&mut Decoder<'_>)->Result<Self>{
                Ok(Self{$($f:r.field()?,)+$($($skip:None,)+)?})
            }
        }
    };
}
macro_rules! choices {
    ($t:ident { $($tag:literal => $v:ident $( { $($f:ident),+ } )? ),+ $(,)? }) => {
        impl Wire for $t {
            fn write(&self, w:&mut Encoder)->Result<()>{
                match self {
                    $(Self::$v $({$($f),+})? => {
                        w.field(&($tag as u8))?;
                        $($(w.field($f)?;)+)?
                    })+
                }
                Ok(())
            }
            fn read(r:&mut Decoder<'_>)->Result<Self>{
                match r.field::<u8>()?{
                    $($tag=>Ok(Self::$v$({$($f:r.field()?),+})?),)+
                    _=>Err(bad(concat!("invalid ",stringify!($t)," tag"))),
                }
            }
        }
    }
}
pub(super) use {choices, fields};

use xrack_runtime::{
    ImageFormat,
    scene3d::{SkyUniformField, SkyUniformType},
};

choices!(SkyUniformType {0=>Bool,1=>Int,2=>Uint,3=>Float,4=>Vec2,5=>Vec3,6=>Vec4,7=>Mat3});
fields!(SkyUniformField { name, kind });
choices!(ImageFormat {0=>Png,1=>Svg,2=>Rgba8});
