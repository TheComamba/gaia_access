use crate::{response::Cell, value::sealed::Scalar};

/// The result of a query written in ADQL, see [`Client::fetch_adql`](crate::Client::fetch_adql).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct UntypedRows {
    /// The names of the columns as the archive reports them, in the order of the query.
    ///
    /// They do not have to be unique. An expression without an alias gets a name from the archive, for example
    /// `COUNT_ALL` or `+`, so give it one with `AS`.
    pub columns: Vec<String>,
    /// The rows, each with one value per column.
    pub rows: Vec<Vec<UntypedValue>>,
}

/// A value whose type is only known when the archive has answered.
///
/// Which variant a column has depends on the type that the archive reports for it, not on the individual value. Every
/// value can be [`Null`](UntypedValue::Null).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum UntypedValue {
    /// A missing value, or a `NaN` that is not in an array: the archive sends both in the same way.
    Null,
    /// A value of type `boolean`.
    Bool(bool),
    /// A value of type `long`, `int`, `short` or `unsignedByte`.
    Integer(i64),
    /// A value of type `double` or `float`. Converting a `float` with `as f32` gives exactly the archive's value.
    ///
    /// The archive also uses `double` for some results that one would expect to be integers, such as the `SUM` of a
    /// `long` column. Large ones are then not exact.
    Float(f64),
    /// A value of type `char`.
    Text(String),
    /// An array. Its elements are all of the same variant, or null.
    Array(Vec<UntypedValue>),
}

impl UntypedValue {
    /// Converts a value of a column with the given type. The error says why that is not possible without changing it.
    pub(crate) fn from_cell(cell: Cell, datatype: &str) -> Result<Self, String> {
        let is_integer = matches!(datatype, "long" | "int" | "short" | "unsignedByte");
        let is_float = matches!(datatype, "float" | "double");
        Ok(match cell {
            Cell::Null => UntypedValue::Null,
            Cell::Array(cells) => UntypedValue::Array(
                cells
                    .into_iter()
                    .enumerate()
                    .map(|(index, cell)| {
                        Self::from_cell(cell, datatype)
                            .map_err(|message| format!("element {index}: {message}"))
                    })
                    .collect::<Result<_, _>>()?,
            ),
            // serde_json reads integers beyond u64 as floats, so a float in an integer column is not exact.
            cell if is_integer => UntypedValue::Integer(i64::decode_element(cell)?),
            cell if is_float => UntypedValue::Float(f64::decode_element(cell)?),
            Cell::Bool(value) => UntypedValue::Bool(value),
            Cell::Integer(_) => UntypedValue::Integer(i64::decode_element(cell)?),
            Cell::Float(value) => UntypedValue::Float(value),
            Cell::Text(value) => UntypedValue::Text(value),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Error, response::Response};

    /// The value of a result with a single row and a single column.
    fn read(datatype: &str, value: &str) -> Result<UntypedValue, Error> {
        let json = format!(
            r#"{{"metadata": [{{"name": "x", "datatype": "{datatype}", "arraysize": "*"}}], "data": [[{value}]]}}"#
        );
        let mut result = Response::parse(&json)?.into_untyped_rows()?;
        assert_eq!(result.columns, ["x"]);
        Ok(result.rows.remove(0).remove(0))
    }

    #[test]
    fn the_type_of_the_column_decides_about_the_variant() {
        use UntypedValue::*;

        for (datatype, value, expected) in [
            ("long", "9223372036854775807", Integer(i64::MAX)),
            ("long", "-9223372036854775808", Integer(i64::MIN)),
            ("int", "5", Integer(5)),
            ("short", "5", Integer(5)),
            ("unsignedByte", "255", Integer(255)),
            ("double", "5", Float(5.0)),
            ("float", "5.1", Float(5.1)),
            ("double", "Infinity", Float(f64::INFINITY)),
            (
                "double",
                "9223372036854775808",
                Float(9223372036854775808.0),
            ),
            ("boolean", "true", Bool(true)),
            ("char", r#""5""#, Text("5".into())),
            ("long", "null", Null),
            ("char", "null", Null),
        ] {
            assert_eq!(
                read(datatype, value).unwrap(),
                expected,
                "{datatype} {value}"
            );
        }
    }

    #[test]
    fn arrays_have_elements_of_the_type_of_the_column() {
        use UntypedValue::*;

        // The archive writes the elements of `long` arrays as strings.
        for (datatype, value, expected) in [
            (
                "long",
                r#"["2206764715068082305"]"#,
                Integer(2206764715068082305),
            ),
            ("int", "[5]", Integer(5)),
            ("double", "[5]", Float(5.0)),
            ("boolean", "[false]", Bool(false)),
            ("char", r#"["5"]"#, Text("5".into())),
            ("float", "[null]", Null),
            ("float", "[[5]]", Array(vec![Float(5.0)])),
        ] {
            assert_eq!(
                read(datatype, value).unwrap(),
                Array(vec![expected]),
                "{datatype} {value}"
            );
        }
        assert_eq!(read("long", "[]").unwrap(), Array(vec![]));
        match read("float", "[NaN]").unwrap() {
            Array(values) => assert!(matches!(values[..], [Float(value)] if value.is_nan())),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn integers_are_exact_or_an_error() {
        for (datatype, value, expected) in [
            ("long", "9223372036854775808", "out of range"),
            ("long", "-9223372036854775809", "expected an integer"),
            ("long", "99999999999999999999", "expected an integer"),
            ("long", r#"["1", "9223372036854775808"]"#, "element 1"),
            ("int", "5.0", "expected an integer"),
            ("char", "9223372036854775808", "out of range"),
            ("double", r#""5""#, "expected a number"),
        ] {
            match read(datatype, value) {
                Err(Error::Decode { column, message }) => {
                    assert_eq!(column, "x");
                    assert!(message.contains(expected), "{message}");
                }
                other => panic!("{datatype} {value}: {other:?}"),
            }
        }
    }

    #[test]
    fn unexpected_structures_are_errors() {
        for json in [
            r#"{"metadata": [{"datatype": "int"}], "data": []}"#,
            r#"{"metadata": [{"name": "x"}], "data": []}"#,
            r#"{"metadata": [{"name": "x", "datatype": "int"}], "data": [[1, 2]]}"#,
            r#"{"metadata": [{"name": "x", "datatype": "int"}], "data": [[1], []]}"#,
        ] {
            let result = Response::parse(json).and_then(Response::into_untyped_rows);
            assert!(matches!(result, Err(Error::InvalidResponse(_))), "{json}");
        }
    }

    #[test]
    fn an_empty_result_still_has_columns() {
        let json = r#"{"metadata": [{"name": "a", "datatype": "int"}, {"name": "a", "datatype": "char"}], "data": []}"#;
        let result = Response::parse(json).unwrap().into_untyped_rows().unwrap();
        assert_eq!(result.columns, ["a", "a"]);
        assert!(result.rows.is_empty());
    }
}
