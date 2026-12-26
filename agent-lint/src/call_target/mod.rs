pub mod python;
mod python_resolve;
pub mod rust;
pub mod script;
mod script_resolve;
mod script_strings;

use crate::source::syntax::Place;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Imported { module: String, path: Vec<String> },
    Global(Vec<String>),
    LocalFunction { id: usize, name: String },
    OwnMethod { owner_id: usize, name: String },
}

pub struct ResolvedCall<'tree> {
    pub call_start: usize,
    pub call: Place<'tree>,
    pub target: Target,
    pub arguments: Option<Place<'tree>>,
    pub is_callback: bool,
    pub skips_first_argument: bool,
    pub preset_keywords: Vec<String>,
}

impl Target {
    pub fn with_member(&self, member: String) -> Option<Self> {
        match self {
            Self::Imported { module, path } => {
                let mut next = path.clone();
                next.push(member);
                Some(Self::Imported { module: module.clone(), path: next })
            }
            Self::Global(path) => {
                let mut next = path.clone();
                next.push(member);
                Some(Self::Global(next))
            }
            Self::LocalFunction { .. } | Self::OwnMethod { .. } => None,
        }
    }

    pub fn last_name(&self) -> Option<&str> {
        match self {
            Self::Imported { path, .. } => path.last().map(String::as_str),
            Self::Global(path) => path.last().map(String::as_str),
            Self::LocalFunction { name, .. } | Self::OwnMethod { name, .. } => Some(name.as_str()),
        }
    }

    pub fn full_segments(&self) -> Vec<&str> {
        match self {
            Self::Imported { module, path } => module.split("::").filter(|part| !part.is_empty()).chain(path.iter().map(String::as_str)).collect(),
            Self::Global(path) => path.iter().map(String::as_str).collect(),
            Self::LocalFunction { name, .. } | Self::OwnMethod { name, .. } => vec![name.as_str()],
        }
    }
}
