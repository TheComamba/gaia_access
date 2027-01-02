#![warn(missing_docs)]
// This crate must not panic, only its tests may.
#![cfg_attr(
    not(test),
    deny(
        clippy::arithmetic_side_effects,
        clippy::disallowed_macros, // The assertions, see clippy.toml.
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::string_slice,
        clippy::todo,
        clippy::unimplemented,
        clippy::unreachable,
        clippy::unwrap_used,
    )
)]

//! A simple, type-safe crate to access data from the [Gaia ESA Archive](https://gea.esac.esa.int/archive/), which
//! contains data on almost two billion stars.
//!
//! Every column of the archive is a typed constant, a [`Column`]. A [`Query`] selects columns and filters rows by
//! [`Condition`]s on them. Each resulting [`Row`] is read by column as well, and the compiler checks that the column was
//! selected and which type it has.
//!
//! Every schema of the archive is a module behind a feature of the same name, which contains a module for each table.
//!
//! ```
//! # #[cfg(feature = "gaiadr3")]
//! # {
//! use gaia_access::gaiadr3::gaia_source as gs;
//!
//! let query = gs::query()
//!     .select((gs::DESIGNATION.required(), gs::TEFF_GSPPHOT))
//!     .filter(gs::PHOT_G_MEAN_MAG.lt(5.0))
//!     .top(3);
//! assert_eq!(
//!     query.to_adql()?,
//!     "SELECT TOP 3 designation, teff_gspphot FROM gaiadr3.gaia_source WHERE (phot_g_mean_mag < 5.0)"
//! );
//! # }
//! # Ok::<(), gaia_access::Error>(())
//! ```
//!
//! [`Query::fetch`] sends the query. The values are read with the same constants, so they cannot be mixed up:
//!
//! ```no_run
//! # #[cfg(feature = "gaiadr3")]
//! # {
//! # use gaia_access::gaiadr3::gaia_source as gs;
//! # let query = gs::query().select((gs::DESIGNATION.required(), gs::TEFF_GSPPHOT));
//! for star in query.fetch()? {
//!     let name: String = star.get(gs::DESIGNATION);
//!     let temperature: Option<f32> = star.get(gs::TEFF_GSPPHOT);
//! }
//! # }
//! # Ok::<(), gaia_access::Error>(())
//! ```

mod batches;
mod client;
mod column;
mod condition;
mod data;
mod error;
mod explanation;
mod query;
mod response;
mod row;
mod selection;
mod table;
mod untyped;
mod value;

#[cfg(test)]
mod test_server;
#[cfg(test)]
mod test_table;

pub use batches::Batches;
pub use client::Client;
pub use column::{Column, ColumnSpec, Required};
pub use condition::Condition;
// Without any feature, there are no tables to export.
#[allow(unused_imports)]
pub use data::*;
pub use error::{Error, HttpError};
pub use query::Query;
pub use row::{Contains, Row};
pub use selection::Selection;
pub use table::Table;
pub use untyped::{UntypedRows, UntypedValue};
pub use value::{Comparable, Integer, Ordered, Value};
