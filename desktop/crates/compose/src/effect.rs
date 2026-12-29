//! Minimal effect graph nodes for `CompositionEffectFactory`: the compositor only needs to be
//! told which Direct2D effect it is and what its properties are.
use windows::core::*;
use windows::Foundation::{IPropertyValue, PropertyValue};
use windows::Graphics::Effects::{IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectSource_Impl, IGraphicsEffect_Impl};
use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COMPOSITE_MODE_DESTINATION_IN;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::System::WinRT::Graphics::Direct2D::*;

pub enum Value {
    F32(f32),
    U32(u32),
    Matrix([f32; 6]),
}

#[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
pub struct Effect {
    id: GUID,
    /// By this an animation finds it.
    name: &'static HSTRING,
    /// The property that can be animated: the first one, under this name.
    lever: &'static str,
    values: Vec<Value>,
    sources: Vec<IGraphicsEffectSource>,
}

impl Effect {
    fn plain(id: GUID, values: Vec<Value>, source: IGraphicsEffectSource) -> IGraphicsEffect {
        Effect { id, name: h!(""), lever: "", values, sources: vec![source] }.into()
    }
    pub fn saturation(source: IGraphicsEffectSource, amount: f32) -> IGraphicsEffect {
        Self::plain(CLSID_D2D1Saturation, vec![Value::F32(amount)], source)
    }
    /// A weak magnifier for the backdrop only. Bilinear sampling with clamped edges.
    pub fn lens(source: IGraphicsEffectSource) -> IGraphicsEffect {
        let values = vec![Value::U32(1), Value::U32(1), Value::Matrix([1.014, 0.0, 0.0, 1.028, -2.0, -1.4]), Value::F32(0.0)];
        Self::plain(CLSID_D2D12DAffineTransform, values, source)
    }
    pub fn blur(source: IGraphicsEffectSource, sigma: f32) -> IGraphicsEffect {
        // Deviation, optimisation (balanced), border (hard: no transparent edge creeping in).
        Self::plain(CLSID_D2D1GaussianBlur, vec![Value::F32(sigma), Value::U32(1), Value::U32(1)], source)
    }
    /// One picture turning into another. What is the same in both stays as it is all the way, which
    /// two pictures fading over each other cannot do. `mix.Weight` 0 shows `a`, 1 shows `b`.
    pub fn mix(a: IGraphicsEffectSource, b: IGraphicsEffectSource) -> IGraphicsEffect {
        Effect { id: CLSID_D2D1CrossFade, name: h!("mix"), lever: "Weight", values: vec![Value::F32(0.0)], sources: vec![a, b] }.into()
    }
    /// `what`, as far as `mask` is opaque.
    pub fn within(what: IGraphicsEffectSource, mask: IGraphicsEffectSource) -> IGraphicsEffect {
        Effect { id: CLSID_D2D1Composite, name: h!(""), lever: "", values: vec![Value::U32(D2D1_COMPOSITE_MODE_DESTINATION_IN.0 as u32)], sources: vec![what, mask] }.into()
    }
}

impl IGraphicsEffect_Impl for Effect_Impl {
    fn Name(&self) -> Result<HSTRING> {
        Ok(self.name.clone())
    }
    fn SetName(&self, _: &HSTRING) -> Result<()> {
        Ok(())
    }
}
impl IGraphicsEffectSource_Impl for Effect_Impl {}
// Windows calls it, with places it has made for the answers.
#[allow(clippy::not_unsafe_ptr_arg_deref)]
impl IGraphicsEffectD2D1Interop_Impl for Effect_Impl {
    fn GetEffectId(&self) -> Result<GUID> {
        Ok(self.id)
    }
    fn GetNamedPropertyMapping(&self, name: &PCWSTR, index: *mut u32, mapping: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING) -> Result<()> {
        unsafe {
            if self.lever.is_empty() || name.to_string()? != self.lever {
                return Err(E_INVALIDARG.into());
            }
            *index = 0;
            *mapping = GRAPHICS_EFFECT_PROPERTY_MAPPING_DIRECT;
        }
        Ok(())
    }
    fn GetPropertyCount(&self) -> Result<u32> {
        Ok(self.values.len() as u32)
    }
    fn GetProperty(&self, i: u32) -> Result<IPropertyValue> {
        match self.values.get(i as usize) {
            Some(Value::F32(v)) => PropertyValue::CreateSingle(*v)?.cast(),
            Some(Value::Matrix(v)) => PropertyValue::CreateSingleArray(v)?.cast(),
            Some(Value::U32(v)) => PropertyValue::CreateUInt32(*v)?.cast(),
            None => Err(E_INVALIDARG.into()),
        }
    }
    fn GetSource(&self, i: u32) -> Result<IGraphicsEffectSource> {
        self.sources.get(i as usize).cloned().ok_or(E_INVALIDARG.into())
    }
    fn GetSourceCount(&self) -> Result<u32> {
        Ok(self.sources.len() as u32)
    }
}
