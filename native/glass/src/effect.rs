//! Two of Direct2D's effects, described the way Windows' compositor wants them. It runs them
//! itself; nothing is drawn here.

use super::Tone;
use windows::core::{implement, IInspectable, Interface, Result, GUID, HSTRING, PCWSTR};
use windows::Foundation::{IPropertyValue, PropertyValue};
use windows::Graphics::Effects::{IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectSource_Impl, IGraphicsEffect_Impl};
use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::System::WinRT::Graphics::Direct2D::{IGraphicsEffectD2D1Interop, IGraphicsEffectD2D1Interop_Impl, GRAPHICS_EFFECT_PROPERTY_MAPPING};
use windows::UI::Composition::{CompositionBackdropBrush, CompositionEffectBrush, CompositionEffectSourceParameter, Compositor};

const SATURATION: GUID = GUID::from_u128(0x5cb2d9cf_327d_459f_a0ce_40c0b2086bf7);
const GAMMA_TRANSFER: GUID = GUID::from_u128(0x409444c4_c419_41a0_b0c1_8cd0c0a18e42);

#[derive(Clone, Copy)]
enum Value {
    Number(f32),
    Flag(bool),
}

#[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
struct Effect {
    id: GUID,
    values: Vec<Value>,
    source: IGraphicsEffectSource,
}

impl IGraphicsEffectSource_Impl for Effect_Impl {}
impl IGraphicsEffect_Impl for Effect_Impl {
    fn Name(&self) -> Result<HSTRING> {
        Ok(HSTRING::new())
    }
    fn SetName(&self, _: &HSTRING) -> Result<()> {
        Ok(())
    }
}
#[allow(non_snake_case)]
impl IGraphicsEffectD2D1Interop_Impl for Effect_Impl {
    fn GetEffectId(&self) -> Result<GUID> {
        Ok(self.id)
    }
    fn GetNamedPropertyMapping(&self, _: &PCWSTR, _: *mut u32, _: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING) -> Result<()> {
        // Nothing is changed later, so nothing has a name.
        Err(E_INVALIDARG.into())
    }
    fn GetPropertyCount(&self) -> Result<u32> {
        Ok(self.values.len() as u32)
    }
    fn GetProperty(&self, index: u32) -> Result<IPropertyValue> {
        let v: IInspectable = match self.values.get(index as usize) {
            Some(Value::Number(n)) => PropertyValue::CreateSingle(*n)?,
            Some(Value::Flag(f)) => PropertyValue::CreateBoolean(*f)?,
            None => return Err(E_INVALIDARG.into()),
        };
        v.cast()
    }
    fn GetSource(&self, index: u32) -> Result<IGraphicsEffectSource> {
        if index == 0 { Ok(self.source.clone()) } else { Err(E_INVALIDARG.into()) }
    }
    fn GetSourceCount(&self) -> Result<u32> {
        Ok(1)
    }
}

/// A brush that shows what's behind the window with stronger colours, and its bright parts held
/// back: each colour c becomes white * c^0.8.
pub fn toned(c: &Compositor, behind: &CompositionBackdropBrush, tone: Tone) -> Result<CompositionEffectBrush> {
    const NAME: &str = "behind";
    let source: IGraphicsEffectSource = CompositionEffectSourceParameter::Create(&NAME.into())?.cast()?;
    let colored: IGraphicsEffect = Effect { id: SATURATION, values: vec![Value::Number(tone.color)], source }.into();
    // Amplitude, exponent, offset and "leave it" for red, green and blue, then for the opacity.
    let mut values = Vec::new();
    for _ in 0..3 {
        values.extend([Value::Number(tone.white), Value::Number(0.8), Value::Number(0.0), Value::Flag(false)]);
    }
    values.extend([Value::Number(1.0), Value::Number(1.0), Value::Number(0.0), Value::Flag(true), Value::Flag(true)]);
    let held: IGraphicsEffect = Effect { id: GAMMA_TRANSFER, values, source: colored.cast()? }.into();
    let brush = c.CreateEffectFactory(&held)?.CreateBrush()?;
    brush.SetSourceParameter(&NAME.into(), behind)?;
    Ok(brush)
}
