//! An immutable vector of indices. The ListView realizes just the visible
//! items. The backing list is replaced as a unit after a filter or sort.

use std::sync::atomic::{AtomicU32, Ordering};

use xaml_collections::{
    IIterable, IIterable_Impl, IIterator, IIterator_Impl, IVector, IVector_Impl, IVectorView,
};
use xaml_core::{HRESULT, IInspectable, Interface, Ref, Result, implement_decl};

use super::super::bindings::{IPropertyValue, PropertyValue};

const NOT_IMPLEMENTED: HRESULT = HRESULT(0x8000_4001_u32 as i32);
const OUT_OF_BOUNDS: HRESULT = HRESULT(0x8000_000B_u32 as i32);

struct Rows {
    count: u32,
}

implement_decl! {
    impl Rows as Rows_Impl: [IVector<IInspectable>, IIterable<IInspectable>]
}

pub(super) fn indices(count: usize) -> Result<IInspectable> {
    let count = i32::try_from(count).map_err(|_| OUT_OF_BOUNDS)?;
    let rows: IVector<IInspectable> = Rows {
        count: count as u32,
    }
    .into();
    Ok(rows.into())
}

impl IIterable_Impl<IInspectable> for Rows_Impl {
    fn First(&self) -> Result<IIterator<IInspectable>> {
        Ok(Walk {
            count: self.count,
            at: AtomicU32::new(0),
        }
        .into())
    }
}

fn batch(start: u32, count: u32, items: &mut [Option<IInspectable>]) -> Result<u32> {
    let mut copied = 0;
    for (item, index) in items.iter_mut().zip(start..count) {
        *item = Some(PropertyValue::CreateInt32(index as i32)?);
        copied += 1;
    }
    Ok(copied)
}

impl IVector_Impl<IInspectable> for Rows_Impl {
    fn GetAt(&self, index: u32) -> Result<IInspectable> {
        if index >= self.count {
            return Err(OUT_OF_BOUNDS.into());
        }
        PropertyValue::CreateInt32(index as i32)
    }

    fn Size(&self) -> Result<u32> {
        Ok(self.count)
    }

    fn GetView(&self) -> Result<IVectorView<IInspectable>> {
        Err(NOT_IMPLEMENTED.into())
    }

    fn IndexOf(&self, value: Ref<IInspectable>, index: &mut u32) -> Result<bool> {
        let row = value
            .as_ref()
            .and_then(|value| value.cast::<IPropertyValue>().ok())
            .and_then(|value| value.GetInt32().ok())
            .and_then(|row| u32::try_from(row).ok())
            .filter(|row| *row < self.count);
        *index = row.unwrap_or(0);
        Ok(row.is_some())
    }

    fn GetMany(&self, start: u32, items: &mut [Option<IInspectable>]) -> Result<u32> {
        batch(start, self.count, items)
    }
    fn SetAt(&self, _: u32, _: Ref<IInspectable>) -> Result<()> {
        Err(NOT_IMPLEMENTED.into())
    }
    fn InsertAt(&self, _: u32, _: Ref<IInspectable>) -> Result<()> {
        Err(NOT_IMPLEMENTED.into())
    }
    fn RemoveAt(&self, _: u32) -> Result<()> {
        Err(NOT_IMPLEMENTED.into())
    }
    fn Append(&self, _: Ref<IInspectable>) -> Result<()> {
        Err(NOT_IMPLEMENTED.into())
    }
    fn RemoveAtEnd(&self) -> Result<()> {
        Err(NOT_IMPLEMENTED.into())
    }
    fn Clear(&self) -> Result<()> {
        Err(NOT_IMPLEMENTED.into())
    }
    fn ReplaceAll(&self, _: &[Option<IInspectable>]) -> Result<()> {
        Err(NOT_IMPLEMENTED.into())
    }
}

struct Walk {
    count: u32,
    at: AtomicU32,
}

implement_decl! {
    impl Walk as Walk_Impl: [IIterator<IInspectable>]
}

impl IIterator_Impl<IInspectable> for Walk_Impl {
    fn Current(&self) -> Result<IInspectable> {
        let index = self.at.load(Ordering::Relaxed);
        if index >= self.count {
            return Err(OUT_OF_BOUNDS.into());
        }
        PropertyValue::CreateInt32(index as i32)
    }

    fn HasCurrent(&self) -> Result<bool> {
        Ok(self.at.load(Ordering::Relaxed) < self.count)
    }

    fn MoveNext(&self) -> Result<bool> {
        if self.HasCurrent()? {
            self.at.fetch_add(1, Ordering::Relaxed);
        }
        self.HasCurrent()
    }

    fn GetMany(&self, items: &mut [Option<IInspectable>]) -> Result<u32> {
        let copied = batch(self.at.load(Ordering::Relaxed), self.count, items)?;
        self.at.fetch_add(copied, Ordering::Relaxed);
        Ok(copied)
    }
}
