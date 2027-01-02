//! Reads the JSON answers of the archive.
//!
//! How the archive writes numbers that are not finite, as observed in December 2026:
//!
//! - `NaN` in an array is a bare `NaN`, which is not valid JSON. This is common, for example in
//!   `fund_freq1_harmonic_ampl_g` of `gaiadr3.vari_cepheid`.
//! - A scalar `NaN` is `null`. This was only seen with `CAST('NaN' AS REAL)` and `CAST('NaN' AS DOUBLE PRECISION)`,
//!   because no stored scalar `NaN` was found.
//! - A scalar infinity is a bare `Infinity` or `-Infinity`. This was only seen with computed values as well.
//! - Infinities and nulls within arrays were not seen. The former are decoded, the latter are an error.

use std::{borrow::Cow, fmt};

use serde::{
    Deserialize, Deserializer,
    de::{MapAccess, SeqAccess, Visitor},
};

use crate::{Error, UntypedRows, UntypedValue, selection::sealed::Selection};

/// The answer to a successful query.
#[derive(Debug, Deserialize)]
pub(crate) struct Response {
    /// One entry per column.
    metadata: Vec<Metadata>,
    data: Vec<Vec<Cell>>,
}

/// What the archive says about a column. Only untyped rows need it, so only they require it.
#[derive(Debug, Deserialize)]
struct Metadata {
    name: Option<String>,
    /// The type of a single value. The column can still be an array.
    datatype: Option<String>,
}

impl Response {
    pub(crate) fn parse(json: &str) -> Result<Self, Error> {
        serde_json::from_str(&mark_non_finite(json))
            .map_err(|error| Error::InvalidResponse(error.to_string()))
    }

    pub(crate) fn row_count(&self) -> usize {
        self.data.len()
    }

    /// Converts the data into the values that the selection describes, one entry per row.
    pub(crate) fn into_values<S: Selection>(self, selection: &S) -> Result<Vec<S::Values>, Error> {
        let mut columns = Vec::new();
        selection.columns(&mut columns);
        check_width("the table", self.metadata.len(), columns.len())?;
        self.data
            .into_iter()
            .map(|cells| {
                check_width("a row", cells.len(), columns.len())?;
                selection.decode(&mut cells.into_iter())
            })
            .collect()
    }

    /// Converts the data as the metadata describes it.
    pub(crate) fn into_untyped_rows(self) -> Result<UntypedRows, Error> {
        let mut columns = Vec::new();
        let mut datatypes = Vec::new();
        for column in self.metadata {
            let (Some(name), Some(datatype)) = (column.name, column.datatype) else {
                let message = "a column has no name or no type".to_string();
                return Err(Error::InvalidResponse(message));
            };
            columns.push(name);
            datatypes.push(datatype);
        }
        let rows = self
            .data
            .into_iter()
            .map(|cells| {
                check_width("a row", cells.len(), columns.len())?;
                cells
                    .into_iter()
                    .zip(columns.iter().zip(&datatypes))
                    .map(|(cell, (name, datatype))| {
                        UntypedValue::from_cell(cell, datatype).map_err(|message| Error::Decode {
                            column: name.clone(),
                            message,
                        })
                    })
                    .collect()
            })
            .collect::<Result<_, _>>()?;
        Ok(UntypedRows { columns, rows })
    }
}

fn check_width(what: &str, width: usize, expected: usize) -> Result<(), Error> {
    if width == expected {
        Ok(())
    } else {
        Err(Error::InvalidResponse(format!(
            "{what} has {width} columns instead of {expected}"
        )))
    }
}

/// A single value as sent by the archive.
///
/// This is only public because it appears in hidden methods of public traits. Its module is private.
#[derive(Clone, Debug, PartialEq)]
pub enum Cell {
    Null,
    Bool(bool),
    /// Holds every integer that serde_json reads without loss.
    Integer(i128),
    Float(f64),
    Text(String),
    Array(Vec<Cell>),
}

impl Cell {
    /// Describes the difference between this cell and the expected type.
    pub(crate) fn is_not(&self, expected: &str) -> String {
        let found = match self {
            Cell::Null => "null".to_string(),
            Cell::Bool(value) => value.to_string(),
            Cell::Integer(value) => value.to_string(),
            Cell::Float(value) => format!("{value:?}"),
            Cell::Text(value) => format!("the text {value:?}"),
            Cell::Array(_) => "an array".to_string(),
        };
        format!("expected {expected}, found {found}")
    }
}

impl<'de> Deserialize<'de> for Cell {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(CellVisitor)
    }
}

struct CellVisitor;

impl<'de> Visitor<'de> for CellVisitor {
    type Value = Cell;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a value or an array")
    }

    fn visit_unit<E>(self) -> Result<Cell, E> {
        Ok(Cell::Null)
    }

    fn visit_bool<E>(self, value: bool) -> Result<Cell, E> {
        Ok(Cell::Bool(value))
    }

    fn visit_i64<E>(self, value: i64) -> Result<Cell, E> {
        Ok(Cell::Integer(value.into()))
    }

    fn visit_u64<E>(self, value: u64) -> Result<Cell, E> {
        Ok(Cell::Integer(value.into()))
    }

    fn visit_f64<E>(self, value: f64) -> Result<Cell, E> {
        Ok(Cell::Float(value))
    }

    fn visit_str<E>(self, value: &str) -> Result<Cell, E> {
        Ok(Cell::Text(value.to_string()))
    }

    fn visit_string<E>(self, value: String) -> Result<Cell, E> {
        Ok(Cell::Text(value))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut elements: A) -> Result<Cell, A::Error> {
        let mut cells = Vec::new();
        while let Some(cell) = elements.next_element()? {
            cells.push(cell);
        }
        Ok(Cell::Array(cells))
    }

    /// Reads what [`mark_non_finite`] writes. The archive itself sends no objects as values.
    fn visit_map<A: MapAccess<'de>>(self, mut entries: A) -> Result<Cell, A::Error> {
        let value = match entries.next_entry::<String, ()>()? {
            Some((key, ())) => match key.as_str() {
                "NaN" => Some(f64::NAN),
                "Infinity" => Some(f64::INFINITY),
                "-Infinity" => Some(f64::NEG_INFINITY),
                _ => None,
            },
            None => None,
        };
        value
            .map(Cell::Float)
            .ok_or_else(|| serde::de::Error::custom("unexpected object as a value"))
    }
}

/// The archive writes numbers that are not finite as bare words, which is not valid JSON. This replaces each of
/// them by an object, for example `{"NaN":null}`. The same words inside strings stay as they are.
fn mark_non_finite(json: &str) -> Cow<'_, str> {
    let bytes = json.as_bytes();
    let mut marked = String::new();
    let mut copied = 0;
    let mut in_string = false;
    let mut position = 0;
    while let Some(byte) = bytes.get(position) {
        match byte {
            b'\\' if in_string => position = position.saturating_add(1),
            b'"' => in_string = !in_string,
            b'N' | b'I' | b'-' if !in_string => {
                let rest = bytes.get(position..).unwrap_or_default();
                let word = ["NaN", "Infinity", "-Infinity"]
                    .into_iter()
                    .find(|word| rest.starts_with(word.as_bytes()));
                if let (Some(word), Some(before)) = (word, json.get(copied..position)) {
                    marked.push_str(before);
                    marked.push_str(&format!("{{\"{word}\":null}}"));
                    position = position.saturating_add(word.len());
                    copied = position;
                    continue;
                }
            }
            _ => {}
        }
        position = position.saturating_add(1);
    }
    if copied == 0 {
        return Cow::Borrowed(json);
    }
    marked.push_str(json.get(copied..).unwrap_or_default());
    Cow::Owned(marked)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_table::*;

    /// Decodes a response with a single row.
    fn decode<S: Selection>(selection: S, row: &str) -> Result<S::Values, Error> {
        let mut columns = Vec::new();
        selection.columns(&mut columns);
        // Copied from a response of the archive, except for the name.
        let metadata = vec![
            r#"{"name": "x", "datatype": "double", "xtype": null, "arraysize": null,
                "description": null, "unit": "deg", "ucd": null, "utype": null}"#;
            columns.len()
        ];
        let json = format!(
            r#"{{"metadata": [{}], "data": [{row}]}}"#,
            metadata.join(", ")
        );
        let mut rows = Response::parse(&json)?.into_values(&selection)?;
        assert_eq!(rows.len(), 1);
        Ok(rows.remove(0))
    }

    /// Asserts that decoding fails with an error that names the column and contains the message.
    #[track_caller]
    fn assert_decode_error<S: Selection>(
        selection: S,
        row: &str,
        expected_column: &str,
        expected_message: &str,
    ) {
        match decode(selection, row) {
            Err(Error::Decode { column, message }) => {
                assert_eq!(column, expected_column);
                assert!(message.contains(expected_message), "{message}");
            }
            Err(other) => panic!("{other:?}"),
            Ok(_) => panic!("{row} was decoded"),
        }
    }

    #[test]
    fn every_scalar_type_is_decoded() {
        let row = decode(
            ((LONG, INT, SHORT, BYTE), (DOUBLE, FLOAT, BOOLEAN, TEXT)),
            r#"[54084976970554113, -2147483648, -32768, 255, 45.00432028915398, 5.1, true, "Gaia \"DR3\" é"]"#,
        );
        assert_eq!(
            row.unwrap(),
            (
                (
                    Some(54084976970554113),
                    Some(i32::MIN),
                    Some(i16::MIN),
                    Some(255)
                ),
                (
                    Some(45.00432028915398),
                    Some(5.1),
                    Some(true),
                    Some("Gaia \"DR3\" é".to_string())
                )
            )
        );
    }

    #[test]
    fn every_array_type_is_decoded() {
        let row = decode(
            (
                (LONGS, INTS, SHORTS, BYTES),
                (DOUBLES, FLOATS, BOOLEANS, TEXTS),
            ),
            r#"[["2206764715068082305", 5], [1, -2], [3], [], [0.1, 2], [5.1], [true, false], ["SB1", "Orbital"]]"#,
        );
        assert_eq!(
            row.unwrap(),
            (
                (
                    Some(vec![2206764715068082305, 5]),
                    Some(vec![1, -2]),
                    Some(vec![3]),
                    Some(vec![])
                ),
                (
                    Some(vec![0.1, 2.0]),
                    Some(vec![5.1]),
                    Some(vec![true, false]),
                    Some(vec!["SB1".to_string(), "Orbital".to_string()])
                )
            )
        );
    }

    #[test]
    fn required_columns_are_not_optional() {
        let row: (i64, Option<f64>) = decode((LONG.required(), DOUBLE), "[1, null]").unwrap();
        assert_eq!(row, (1, None));
    }

    #[test]
    fn nulls_are_none() {
        assert_eq!(
            decode((LONG, FLOAT, TEXT, FLOATS), "[null, null, null, null]").unwrap(),
            (None, None, None, None)
        );
    }

    #[test]
    fn extreme_integers_are_exact() {
        let row = decode(
            (LONG, LONG, LONGS),
            r#"[9223372036854775807, -9223372036854775808, ["-9223372036854775808"]]"#,
        );
        assert_eq!(
            row.unwrap(),
            (Some(i64::MAX), Some(i64::MIN), Some(vec![i64::MIN]))
        );
    }

    #[test]
    fn numbers_that_are_not_finite_are_decoded() {
        let (double, float, floats, doubles) = decode(
            (DOUBLE, FLOAT, FLOATS, DOUBLES),
            "[NaN, -Infinity, [0.18879923, NaN,NaN], [Infinity,-Infinity, -1.5]]",
        )
        .unwrap();
        assert!(double.unwrap().is_nan());
        assert_eq!(float, Some(f32::NEG_INFINITY));
        let floats = floats.unwrap();
        assert_eq!(floats[0], 0.18879923);
        assert!(floats[1].is_nan() && floats[2].is_nan());
        assert_eq!(doubles.unwrap(), [f64::INFINITY, f64::NEG_INFINITY, -1.5]);
    }

    #[test]
    fn text_keeps_the_names_of_numbers() {
        let row = decode(
            (TEXT, TEXT, DOUBLE, TEXTS),
            r#"["NaN", "a \" NaN, -Infinity \\", NaN, ["Infinity", "\\\"NaN"]]"#,
        )
        .unwrap();
        assert_eq!(row.0.unwrap(), "NaN");
        assert_eq!(row.1.unwrap(), "a \" NaN, -Infinity \\");
        assert!(row.2.unwrap().is_nan());
        assert_eq!(row.3.unwrap(), ["Infinity", "\\\"NaN"]);
    }

    #[test]
    fn valid_json_is_not_copied() {
        let json = r#"{"data": [["NaN", -1.5]]}"#;
        assert!(matches!(mark_non_finite(json), Cow::Borrowed(_)));
    }

    #[test]
    fn null_in_a_required_column_is_an_error() {
        assert_decode_error((LONG, TEXT.required()), "[1, null]", "text", "null");
    }

    #[test]
    fn numbers_out_of_range_are_errors() {
        assert_decode_error(BYTE, "[256]", "byte", "256 is out of range for u8");
        assert_decode_error(BYTE, "[-1]", "byte", "out of range");
        assert_decode_error(SHORT, "[32768]", "short", "out of range");
        assert_decode_error(INT, "[2147483648]", "int", "out of range");
        assert_decode_error(LONG, "[9223372036854775808]", "long", "out of range");
        assert_decode_error(FLOAT, "[1e300]", "float", "out of range");
        assert_decode_error(LONGS, r#"[["9223372036854775808"]]"#, "longs", "element 0");
        assert_decode_error(SHORTS, "[[1, 32768]]", "shorts", "element 1");
    }

    #[test]
    fn wrong_types_are_errors() {
        assert_decode_error(LONG, r#"["5"]"#, "long", "expected an integer");
        assert_decode_error(LONG, "[5.0]", "long", "expected an integer");
        assert_decode_error(LONG, "[NaN]", "long", "expected an integer");
        assert_decode_error(LONGS, "[[1, Infinity]]", "longs", "expected an integer");
        assert_decode_error(INTS, r#"[["5"]]"#, "ints", "expected an integer");
        assert_decode_error(DOUBLE, r#"["NaN"]"#, "double", "expected a number");
        assert_decode_error(DOUBLES, r#"[["5.0"]]"#, "doubles", "expected a number");
        assert_decode_error(BOOLEAN, "[1]", "boolean", "expected a boolean");
        assert_decode_error(TEXT, "[true]", "text", "expected text");
        assert_decode_error(FLOATS, "[5.0]", "floats", "expected an array");
        assert_decode_error(FLOAT, "[[5.0]]", "float", "expected a number");
        assert_decode_error(FLOATS, "[[1.0, null]]", "floats", "element 1");
    }

    #[test]
    fn unexpected_structures_are_errors() {
        for json in [
            "",
            "<html>",
            r#"{"metadata": []}"#,
            r#"{"metadata": [{"name": "long"}], "data": [[1]"#,
            r#"{"metadata": [{"name": "long"}], "data": [[{"a": null}]]}"#,
            r#"{"metadata": [{"name": "long"}], "data": [[1, 2]]}"#,
            r#"{"metadata": [{"name": "long"}], "data": [[]]}"#,
            r#"{"metadata": [], "data": []}"#,
        ] {
            let rows = Response::parse(json).and_then(|response| response.into_values(&LONG));
            assert!(matches!(rows, Err(Error::InvalidResponse(_))), "{json}");
        }
    }

    #[test]
    fn an_empty_result_has_no_rows() {
        let json = r#"{"metadata": [{"name": "long"}], "data": []}"#;
        let rows = Response::parse(json).unwrap().into_values(&LONG).unwrap();
        assert!(rows.is_empty());
    }

    #[test]
    fn rows_keep_their_order() {
        let json = r#"{"metadata": [{}, {}], "data": [[2, "b"], [1, null], [3, "a"]]}"#;
        let rows = Response::parse(json).unwrap();
        assert_eq!(
            rows.into_values(&(INT.required(), TEXT)).unwrap(),
            [
                (2, Some("b".to_string())),
                (1, None),
                (3, Some("a".to_string()))
            ]
        );
    }

    #[test]
    fn one_bad_row_fails_the_whole_result() {
        let rows = |data: &str| {
            let json = format!(r#"{{"metadata": [{{}}], "data": {data}}}"#);
            Response::parse(&json)?.into_values(&INT)
        };
        assert!(matches!(rows("[[1], [true]]"), Err(Error::Decode { .. })));
        match rows("[[1], [2, 3]]") {
            Err(Error::InvalidResponse(message)) => {
                assert_eq!(message, "a row has 2 columns instead of 1")
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_table_must_have_the_selected_columns() {
        let json = r#"{"metadata": [{}, {}], "data": []}"#;
        let error = Response::parse(json)
            .unwrap()
            .into_values(&INT)
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "cannot read the archive's answer: the table has 2 columns instead of 1"
        );
    }

    #[test]
    fn only_bare_words_are_marked() {
        let cases = [
            ("[NaN]", r#"[{"NaN":null}]"#),
            ("[-Infinity,-1]", r#"[{"-Infinity":null},-1]"#),
            (r#"["é NaN",NaN,"ü"]"#, r#"["é NaN",{"NaN":null},"ü"]"#),
            (r#"["\\",Infinity]"#, r#"["\\",{"Infinity":null}]"#),
            (r#"["\"",Infinity]"#, r#"["\"",{"Infinity":null}]"#),
            ("[null, 1e-5]", "[null, 1e-5]"),
            ("", ""),
        ];
        for (json, expected) in cases {
            assert_eq!(mark_non_finite(json), expected);
        }
    }

    #[test]
    fn objects_are_not_values() {
        for value in ["{}", r#"{"NaN": 1}"#, r#"{"NaN": null, "a": null}"#, "nan"] {
            let error = decode(DOUBLE, &format!("[{value}]")).unwrap_err();
            assert!(matches!(error, Error::InvalidResponse(_)), "{error:?}");
        }
    }
}
