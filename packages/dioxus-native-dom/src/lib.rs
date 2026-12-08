#![cfg_attr(docsrs, feature(doc_cfg))]

//! Core headless native renderer for Dioxus.
//!
//! ## Feature flags
//!  - `default`: Enables the features listed below.
//!  - `accessibility`: Enables [`accesskit`](https://docs.rs/accesskit/latest/accesskit/) accessibility support.
//!  - `hot-reload`: Enables hot-reloading of Dioxus RSX.
//!  - `menu`: Enables the [`muda`](https://docs.rs/muda/latest/muda/) menubar.
//!  - `tracing`: Enables tracing support.

mod back_handlers;
mod dioxus_document;
mod events;
mod mutation_buffer;
mod mutation_writer;
mod page_visibility;
mod write_once_attr;
pub use back_handlers::{
    BackHandlers, CloseHandlers, ForwardHandlers, use_back_handler, use_close_handler,
    use_forward_handler,
};
pub use blitz_dom::DocumentConfig;
pub use blitz_dom::MediaState;
pub use blitz_traits::events::MediaEventKind;
pub use blitz_traits::events::{BlitzWheelPhase, BlitzWheelSource};
pub use dioxus_document::{DioxusDocument, DocumentHandle};
pub use events::{
    MediaHandle, NativeFocusData, NativeImageData, NativeMediaData, NativeScrollData,
    NativeTouchData, NativeVisibleData, NativeWheelData, NodeHandle, synthetic_click_event,
    synthetic_form_event,
};
pub use page_visibility::use_page_visible;
#[doc(hidden)]
pub use page_visibility::{Hidden, WindowVisibility};
pub use write_once_attr::{CustomWidgetAttr, SubDocumentAttr};

pub use blitz_dom::NodeId;
use blitz_dom::{LocalName, Namespace, QualName};

pub(crate) fn qual_name(local_name: &str, ns: Namespace) -> QualName {
    QualName {
        prefix: None,
        ns,
        local: LocalName::from(local_name),
    }
}

// Syntax sugar to make tracing calls less noisy in function below
macro_rules! trace {
    ($pattern:literal) => {{
        #[cfg(feature = "tracing")]
        tracing::debug!($pattern);
    }};
    ($pattern:literal, $item1:expr) => {{
        #[cfg(feature = "tracing")]
        tracing::debug!($pattern, $item1);
    }};
    ($pattern:literal, $item1:expr, $item2:expr) => {{
        #[cfg(feature = "tracing")]
        tracing::debug!($pattern, $item1, $item2);
    }};
    ($pattern:literal, $item1:expr, $item2:expr, $item3:expr) => {{
        #[cfg(feature = "tracing")]
        tracing::debug!($pattern, $item1, $item2);
    }};
    ($pattern:literal, $item1:expr, $item2:expr, $item3:expr, $item4:expr) => {{
        #[cfg(feature = "tracing")]
        tracing::debug!($pattern, $item1, $item2, $item3, $item4);
    }};
}
pub(crate) use trace;
