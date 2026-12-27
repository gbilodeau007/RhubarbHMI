//! The RhubarbHMI project (`.hmiproj`): connections, HMI tags, screens and alarms, stored as
//! JSON. The IDE writes it, the runtime runs it.

mod alarm;
pub mod project;
mod script;
mod validate;

pub use alarm::{Alarm, Class, When};
pub use pi_opcua::plc_types::PlcType;
pub use project::*;
pub use script::{Reference, Refers, Script, references};
pub use validate::{Place, Problem};
