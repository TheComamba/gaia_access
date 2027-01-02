use std::fmt::Debug;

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
pub trait Value: sealed::Value + Clone + Debug + 'static {
    /// How a [row](crate::Row) lends a value: `&str` for text, a slice for arrays, and the type itself for everything
    /// else.
    type Borrowed<'a>: Copy + Debug;

    /// Lends the value without copying text or arrays.
    #[doc(hidden)]
    fn borrow(&self) -> Self::Borrowed<'_>;

    /// Copies what [`borrow`](Value::borrow) lends.
    #[doc(hidden)]
    fn from_borrowed(value: Self::Borrowed<'_>) -> Self;
}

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

/// A [`Value`] that can be the key of a [download in batches](crate::Client::fetch_batched): `i64`, `i32`, `i16` and
/// `u8`.
#[diagnostic::on_unimplemented(
    message = "a column of type `{Self}` cannot be the key of a download in batches",
    note = "use a column of integers, such as `source_id`"
)]
pub trait Integer: Ordered {}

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

        impl Value for $type {
            type Borrowed<'a> = $type;

            fn borrow(&self) -> $type {
                *self
            }

            fn from_borrowed(value: $type) -> Self {
                value
            }
        }

        impl Comparable for $type {
            type Operand<'a> = $type;

            fn render(value: $type) -> Result<String, String> {
                Ok(value.to_string())
            }
        }

        impl Ordered for $type {}

        impl Integer for $type {}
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
        impl Value for $type {
            type Borrowed<'a> = $type;

            fn borrow(&self) -> $type {
                *self
            }

            fn from_borrowed(value: $type) -> Self {
                value
            }
        }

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

impl Value for bool {
    type Borrowed<'a> = bool;

    fn borrow(&self) -> bool {
        *self
    }

    fn from_borrowed(value: bool) -> Self {
        value
    }
}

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

impl Value for String {
    type Borrowed<'a> = &'a str;

    fn borrow(&self) -> &str {
        self
    }

    fn from_borrowed(value: &str) -> Self {
        value.to_string()
    }
}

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

impl<V: Value + sealed::Scalar> Value for Vec<V> {
    type Borrowed<'a> = &'a [V];

    fn borrow(&self) -> &[V] {
        self
    }

    fn from_borrowed(value: &[V]) -> Self {
        value.to_vec()
    }
}

#[cfg(test)]
mod tests {
    use super::{sealed::Value as _, *};

    #[test]
    fn integers_are_rendered_up_to_their_limits() {
        assert_eq!(i64::render(i64::MIN).unwrap(), "-9223372036854775808");
        assert_eq!(i64::render(i64::MAX).unwrap(), "9223372036854775807");
        assert_eq!(i32::render(i32::MIN).unwrap(), "-2147483648");
        assert_eq!(i16::render(i16::MIN).unwrap(), "-32768");
        assert_eq!(u8::render(u8::MAX).unwrap(), "255");
    }

    #[test]
    fn floats_are_rendered_without_loss_and_with_a_decimal_point() {
        for value in [
            0.0,
            -0.0,
            1.0,
            0.1 + 0.2,
            1e15,
            1e16,
            1e-5,
            -1e300,
            1.5e300,
            f64::MAX,
            f64::MIN,
            f64::MIN_POSITIVE,
            f64::from_bits(1),
        ] {
            let adql = f64::render(value).unwrap();
            let parsed: f64 = adql.parse().unwrap();
            assert_eq!(parsed.to_bits(), value.to_bits(), "{adql}");
            // Without it, the archive takes a number with an exponent for a column name.
            assert!(adql.contains('.'), "{adql}");
        }
    }

    #[test]
    fn narrow_floats_are_rendered_as_the_archive_compares_them() {
        // The archive sends 2.5482864 for a value that only equals 2.5482864379882812.
        for value in [2.5482864, f32::MAX, f32::MIN_POSITIVE, f32::from_bits(1)] {
            let parsed: f64 = f32::render(value).unwrap().parse().unwrap();
            assert_eq!(parsed, f64::from(value));
            assert_eq!(parsed as f32, value);
        }
    }

    #[test]
    fn text_is_quoted() {
        assert_eq!(String::render("").unwrap(), "''");
        assert_eq!(String::render("'").unwrap(), "''''");
        // Only quotes have a special meaning in ADQL.
        assert_eq!(String::render(r#"é \ "%"#).unwrap(), r#"'é \ "%'"#);
    }

    #[test]
    fn floats_accept_integers() {
        assert_eq!(f64::decode(Cell::Integer(-5)), Ok(-5.0));
        assert_eq!(f32::decode(Cell::Integer(5)), Ok(5.0));
    }

    #[test]
    fn narrowing_keeps_what_f32_can_hold() {
        assert_eq!(f32::decode(Cell::Float(f32::MAX.into())), Ok(f32::MAX));
        assert_eq!(f32::decode(Cell::Float(f64::INFINITY)), Ok(f32::INFINITY));
        assert!(f32::decode(Cell::Float(f64::NAN)).unwrap().is_nan());
        assert_eq!(
            f32::decode(Cell::Float(-1e39)),
            Err("-1e39 is out of range for f32".to_string())
        );
    }

    #[test]
    fn long_elements_must_be_integers() {
        for text in ["", "5.0", " 5", "NaN"] {
            assert_eq!(
                Vec::<i64>::decode(Cell::Array(vec![Cell::Text(text.into())])),
                Err(format!(
                    "element 0: {text:?} is not an integer that fits i64"
                ))
            );
        }
    }

    #[test]
    fn errors_describe_what_was_found() {
        let cases = [
            (Cell::Null, "null"),
            (Cell::Bool(false), "false"),
            (Cell::Float(1.0), "1.0"),
            (Cell::Text("a".into()), "the text \"a\""),
            (Cell::Array(vec![]), "an array"),
        ];
        for (cell, found) in cases {
            assert_eq!(
                i32::decode(cell),
                Err(format!("expected an integer, found {found}"))
            );
        }
    }
}
