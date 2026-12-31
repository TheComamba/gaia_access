use crate::response::Cell;

/// A type that a column of the archive can have.
///
/// These are `i64`, `i32`, `i16`, `u8`, `f64`, `f32`, `bool`, `String`, and a `Vec` of any of them. The trait is
/// sealed, so it cannot be implemented for other types.
///
/// # NaN
///
/// Arrays of `f64` and `f32` can contain `NaN`, and in some columns often do. A column that is not an array appears to
/// be null instead: the archive sends a computed scalar `NaN` as null, so it cannot be told apart from a missing value.
pub trait Value: sealed::Value {}

/// A [`Value`] that conditions can compare for equality: everything except arrays.
pub trait Comparable: Value {
    /// What a column of this type is compared with: `&str` for text, and the type itself for everything else.
    type Operand<'a>;

    /// Renders a value in ADQL. The error says why that is not possible.
    #[doc(hidden)]
    fn render(value: Self::Operand<'_>) -> Result<String, String>;
}

/// A [`Value`] that conditions can compare by size: numbers and text.
pub trait Ordered: Comparable {}

/// Other crates cannot name the traits in here, and so cannot implement the public traits that require them.
pub(crate) mod sealed {
    use super::Cell;

    pub trait Value: Sized {
        /// Decodes a cell that is not null. The error says what is wrong with it.
        fn decode(cell: Cell) -> Result<Self, String>;
    }

    /// A value that is not an array.
    pub trait Scalar: Value {
        /// Decodes an element of an array.
        fn decode_element(cell: Cell) -> Result<Self, String> {
            Self::decode(cell)
        }
    }
}

macro_rules! impl_integer {
    ($($type:ident),*) => {$(
        impl sealed::Value for $type {
            fn decode(cell: Cell) -> Result<Self, String> {
                match cell {
                    Cell::Integer(value) => value
                        .try_into()
                        .map_err(|_| format!("{value} is out of range for {}", stringify!($type))),
                    other => Err(other.is_not("an integer")),
                }
            }
        }

        impl Value for $type {}

        impl Comparable for $type {
            type Operand<'a> = $type;

            fn render(value: $type) -> Result<String, String> {
                Ok(value.to_string())
            }
        }

        impl Ordered for $type {}
    )*};
}

impl_integer!(i64, i32, i16, u8);

impl sealed::Scalar for i64 {
    /// The archive writes the elements of `long` arrays as strings, unlike scalar `long` values.
    fn decode_element(cell: Cell) -> Result<Self, String> {
        match cell {
            Cell::Text(text) => text
                .parse()
                .map_err(|_| format!("{text:?} is not an integer that fits i64")),
            other => <Self as sealed::Value>::decode(other),
        }
    }
}

impl sealed::Scalar for i32 {}
impl sealed::Scalar for i16 {}
impl sealed::Scalar for u8 {}
impl sealed::Scalar for f64 {}
impl sealed::Scalar for f32 {}
impl sealed::Scalar for bool {}
impl sealed::Scalar for String {}

impl sealed::Value for f64 {
    fn decode(cell: Cell) -> Result<Self, String> {
        match cell {
            Cell::Float(value) => Ok(value),
            Cell::Integer(value) => Ok(value as f64),
            other => Err(other.is_not("a number")),
        }
    }
}

impl sealed::Value for f32 {
    /// The archive writes a `float` with as many digits as required to identify it, so narrowing gives the original.
    fn decode(cell: Cell) -> Result<Self, String> {
        let wide = <f64 as sealed::Value>::decode(cell)?;
        let value = wide as f32;
        if wide.is_finite() && !value.is_finite() {
            return Err(format!("{wide:?} is out of range for f32"));
        }
        Ok(value)
    }
}

macro_rules! impl_float {
    ($($type:ident),*) => {$(
        impl Value for $type {}

        impl Comparable for $type {
            type Operand<'a> = $type;

            fn render(value: $type) -> Result<String, String> {
                if value.is_finite() {
                    Ok(render_float(value.into()))
                } else {
                    Err(format!("{value} cannot be compared with"))
                }
            }
        }

        impl Ordered for $type {}
    )*};
}

impl_float!(f64, f32);

/// Renders a finite number exactly.
///
/// An `f32` has to be widened first: the archive compares `float` columns as `double`, so the short form of an `f32`
/// is not equal to the value in the archive.
fn render_float(value: f64) -> String {
    // The debug format uses an exponent for very large and very small numbers.
    let adql = format!("{value:?}");
    match adql.split_once('e') {
        // The archive can take 1e300 for a column name, but accepts 1.0e300.
        Some((mantissa, exponent)) if !mantissa.contains('.') => format!("{mantissa}.0e{exponent}"),
        _ => adql,
    }
}

impl sealed::Value for bool {
    fn decode(cell: Cell) -> Result<Self, String> {
        match cell {
            Cell::Bool(value) => Ok(value),
            other => Err(other.is_not("a boolean")),
        }
    }
}

impl Value for bool {}

impl Comparable for bool {
    type Operand<'a> = bool;

    /// The archive rejects booleans without quotes.
    fn render(value: bool) -> Result<String, String> {
        Ok(format!("'{value}'"))
    }
}

impl sealed::Value for String {
    fn decode(cell: Cell) -> Result<Self, String> {
        match cell {
            Cell::Text(value) => Ok(value),
            other => Err(other.is_not("text")),
        }
    }
}

impl Value for String {}

impl Comparable for String {
    type Operand<'a> = &'a str;

    fn render(value: &str) -> Result<String, String> {
        Ok(format!("'{}'", value.replace('\'', "''")))
    }
}

impl Ordered for String {}

impl<V: sealed::Scalar> sealed::Value for Vec<V> {
    fn decode(cell: Cell) -> Result<Self, String> {
        match cell {
            Cell::Array(cells) => cells
                .into_iter()
                .enumerate()
                .map(|(index, cell)| {
                    V::decode_element(cell).map_err(|message| format!("element {index}: {message}"))
                })
                .collect(),
            other => Err(other.is_not("an array")),
        }
    }
}

impl<V: Value + sealed::Scalar> Value for Vec<V> {}
