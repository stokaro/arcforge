//! The application object. WinUI asks it for the types of its controls.

use std::sync::OnceLock;

use xaml_core::{Array, HSTRING, Interface, Ref, Result, implement_decl};

use super::bindings::*;

struct Overrides {
    controls: OnceLock<XamlControlsXamlMetaDataProvider>,
}

implement_decl! {
    #[compose]
    impl Overrides as Overrides_Impl: [IApplicationOverrides, IXamlMetadataProvider]
}

impl Overrides {
    fn controls(&self) -> Result<XamlControlsXamlMetaDataProvider> {
        if let Some(controls) = self.controls.get() {
            return Ok(controls.clone());
        }
        let controls = XamlControlsXamlMetaDataProvider::new()?;
        Ok(self.controls.get_or_init(|| controls).clone())
    }
}

impl IApplicationOverrides_Impl for Overrides_Impl {
    fn OnLaunched(&self, _: Ref<LaunchActivatedEventArgs>) -> Result<()> {
        super::desktop::launch()
    }
}

impl IXamlMetadataProvider_Impl for Overrides_Impl {
    fn GetXamlType(&self, r#type: &TypeName) -> Result<IXamlType> {
        self.controls()?.GetXamlType(r#type)
    }

    fn GetXamlTypeByFullName(&self, name: &HSTRING) -> Result<IXamlType> {
        self.controls()?
            .GetXamlTypeByFullName(&name.to_string_lossy())
    }

    fn GetXmlnsDefinitions(&self) -> Result<Array<XmlnsDefinition>> {
        self.controls()?.GetXmlnsDefinitions()
    }
}

pub(super) fn create() -> Result<Application> {
    Application::compose(Overrides {
        controls: OnceLock::new(),
    })
}

/// Add the Fluent styles. Without them the controls have no templates.
pub(super) fn add_styles(application: &Application) -> Result<()> {
    let styles = XamlControlsResources::new()?;
    application
        .Resources()?
        .MergedDictionaries()?
        .Append(&styles.cast::<ResourceDictionary>()?)
}
