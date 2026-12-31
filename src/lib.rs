#![warn(missing_docs)]

//! A simple, type-safe crate to access data from the [Gaia ESA Archive](https://gea.esac.esa.int/archive/), which
//! contains data on almost two billion stars.
//!
//! Every column of the archive is a typed constant, a [`Column`]. A [`Query`] selects columns and filters rows by
//! [`Condition`]s on them. The types of the columns determine the type of the resulting rows.

mod column;
mod condition;
mod error;
mod query;
mod response;
mod selection;
mod table;
mod value;

#[cfg(test)]
mod test_table;

pub use column::{Column, Required};
pub use condition::Condition;
pub use error::{Error, HttpError};
pub use query::Query;
pub use selection::Selection;
pub use table::Table;
pub use value::{Comparable, Ordered, Value};
