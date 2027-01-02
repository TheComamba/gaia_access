"""Tests of generate_code.py. They run offline and write only to temporary folders."""

import contextlib
import io
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import requests

import generate_code
from generate_code import GaiaError

TABLES_XML = """<?xml version="1.0" encoding="UTF-8"?>
<vod:tableset xmlns:vod="http://www.ivoa.net/xml/VODataService/v1.1">
  <schema>
    <name>zeta</name>
    <description>Data release Z</description>
    <table>
      <name>zeta.stars</name>
      <description>All the stars</description>
      <column><name>ra</name><description>Right ascension</description><unit>deg</unit></column>
      <column><name>"size"</name><description> </description><unit>NULL</unit></column>
      <column><name>flux</name><unit>e-  s**-1</unit></column>
    </table>
    <table><name>zeta.empty_descriptions</name><column><name>type</name></column></table>
  </schema>
  <schema><name>alpha</name><table><name>alpha.t</name><column><name>id</name></column></table></schema>
  <schema><name>uploads</name></schema>
</vod:tableset>
"""

TYPES = [
    ["zeta.stars", "ra", "double", None],
    ["zeta.stars", '"size"', "int", None],
    ["zeta.stars", "flux", "float", "*"],
    ["zeta.empty_descriptions", "type", "char", "*"],
    ["alpha.t", "id", "long", None],
]

CARGO_TOML = """[package]
name = "x"

[features]
# begin generated
old = []
# end generated

[other]
"""


def response(status=200, content_type="application/json", content=b"{}"):
    result = requests.Response()
    result.status_code = status
    result.reason = "Reason"
    result.headers["Content-Type"] = content_type
    result.encoding = "utf-8"
    result._content = content if isinstance(content, bytes) else content.encode()
    return result


def types_answer(rows, names=generate_code.TYPES_QUERY_COLUMNS):
    answer = mock.Mock()
    answer.json.return_value = {"metadata": [{"name": name} for name in names], "data": rows}
    return answer


class TestCase(unittest.TestCase):
    def setUp(self):
        # The script reports its progress.
        self.enterContext(contextlib.redirect_stdout(io.StringIO()))

    def patch(self, name, value):
        return self.enterContext(mock.patch.object(generate_code, name, value))


class DownloadTest(TestCase):
    def setUp(self):
        super().setUp()
        self.sleep = self.enterContext(mock.patch.object(generate_code.time, "sleep"))
        self.request = self.enterContext(mock.patch.object(generate_code.requests, "request"))

    def delays(self):
        return [call.args[0] for call in self.sleep.call_args_list]

    def test_success_needs_one_request(self):
        self.request.side_effect = [response(content=b"[1]")]
        self.assertEqual(generate_code.download("sync", "json", method="POST").content, b"[1]")
        self.request.assert_called_once_with(
            url=f"{generate_code.ARCHIVE_URL}/sync", timeout=generate_code.TIMEOUT, method="POST"
        )
        self.assertEqual(self.delays(), [])

    def test_temporary_failures_are_repeated(self):
        self.request.side_effect = [
            response(503),
            requests.ConnectionError("refused"),
            requests.Timeout("slow"),
            response(content=b"[1]"),
        ]
        self.assertEqual(generate_code.download("sync", "json").content, b"[1]")
        self.assertEqual(self.delays(), generate_code.RETRY_DELAYS[:3])

    def test_gives_up_after_the_last_delay(self):
        self.request.side_effect = lambda **_: response(503, "text/html", "<p><b>Message: </b>busy</p>")
        with self.assertRaisesRegex(GaiaError, "(?s)HTTP 503.*Message: busy"):
            generate_code.download("sync", "json")
        self.assertEqual(self.delays(), generate_code.RETRY_DELAYS)
        self.assertEqual(self.request.call_count, len(generate_code.RETRY_DELAYS) + 1)

    def test_gives_up_on_a_dead_connection(self):
        self.request.side_effect = requests.ConnectionError("refused")
        with self.assertRaisesRegex(GaiaError, "refused"):
            generate_code.download("sync", "json")

    def test_other_errors_are_not_repeated(self):
        self.request.side_effect = [response(400, "text/html", "<title>Bad query</title>")]
        with self.assertRaisesRegex(GaiaError, "(?s)HTTP 400.*Bad query"):
            generate_code.download("sync", "json")
        self.assertEqual(self.delays(), [])

    def test_unexpected_content_type_is_an_error(self):
        self.request.side_effect = [response(content_type="text/html", content="<p>Maintenance</p>")]
        with self.assertRaisesRegex(GaiaError, "(?s)Expected json.*text/html.*Maintenance"):
            generate_code.download("sync", "json")

    def test_content_type_ignores_case(self):
        self.request.side_effect = [response(content_type="Text/XML;charset=UTF-8")]
        generate_code.download("tables", "xml")


class SummarizeHtmlTest(unittest.TestCase):
    def test_titles_and_paragraphs_are_joined(self):
        page = "<html><TITLE>Error</TITLE><p class='x'>a\n <b>b</b> &lt;c&gt;</p><div>no</div><p> </p></html>"
        self.assertEqual(generate_code.summarize_html(page), "Error - a b <c>")

    def test_other_text_has_no_message(self):
        self.assertEqual(generate_code.summarize_html("oops"), "(no readable message found)")

    def test_long_messages_are_cut(self):
        self.assertEqual(len(generate_code.summarize_html(f"<p>{'x' * 1000}</p>")), 500)


class DownloadTypesTest(TestCase):
    def types(self, answer):
        self.patch("download", mock.Mock(return_value=answer))
        return generate_code.download_types()

    def test_types_are_found_by_table_and_column(self):
        types = self.types(types_answer([["s.t", "a", "char", "*"], ["s.u", "a", "int", None]]))
        self.assertEqual(types, {("s.t", "a"): ("char", "*"), ("s.u", "a"): ("int", None)})

    def test_repeated_columns_are_errors(self):
        with self.assertRaisesRegex(GaiaError, "s.t.a twice"):
            self.types(types_answer([["s.t", "a", "int", None]] * 2))

    def test_unexpected_answers_are_errors(self):
        invalid_json = mock.Mock()
        invalid_json.json.side_effect = ValueError("no JSON")
        no_data = mock.Mock()
        no_data.json.return_value = {"metadata": []}
        answers = {
            "invalid JSON": invalid_json,
            "no data": no_data,
            "swapped columns": types_answer([], ["column_name", "table_name", "datatype", "arraysize"]),
            "short row": types_answer([["s.t", "a", "int"]]),
        }
        for name, answer in answers.items():
            with self.subTest(name), self.assertRaisesRegex(GaiaError, "Unexpected"):
                self.types(answer)


class DownloadSchemasTest(TestCase):
    def schemas(self, xml):
        self.patch("download", mock.Mock(return_value=response(content=xml)))
        return generate_code.download_schemas()

    def schema(self, content):
        return self.schemas(f"<tableset><schema><name>s</name>{content}</schema></tableset>")

    def test_everything_is_read(self):
        schemas = self.schemas(TABLES_XML)
        self.assertEqual(list(schemas), ["zeta", "alpha", "uploads"])
        self.assertEqual(schemas["uploads"], {"description": None, "tables": {}})
        self.assertEqual(
            schemas["zeta"]["tables"]["stars"],
            {
                "description": "All the stars",
                "columns": {
                    "ra": {"description": "Right ascension", "unit": "deg"},
                    '"size"': {"description": None, "unit": "NULL"},
                    "flux": {"description": None, "unit": "e-  s**-1"},
                },
            },
        )

    def test_inconsistent_documents_are_errors(self):
        column = "<column><name>a</name></column>"
        table = f"<table><name>s.t</name>{column}</table>"
        cases = {
            "lists a twice": f"<table><name>s.t</name>{column}{column}</table>",
            "lists t twice": table + table,
            "table other.t is listed in the schema s": "<table><name>other.t</name></table>",
            "column without a name": "<table><name>s.t</name><column/></table>",
            "table without a name": "<table><name> </name></table>",
        }
        for message, content in cases.items():
            with self.subTest(message), self.assertRaisesRegex(GaiaError, message):
                self.schema(content)

    def test_invalid_xml_is_an_error(self):
        with self.assertRaisesRegex(GaiaError, "not valid"):
            self.schemas("<tableset>")


class TypeTest(unittest.TestCase):
    def test_known_types(self):
        cases = {
            ("boolean", None): "bool",
            ("unsignedByte", None): "u8",
            ("short", None): "i16",
            ("int", None): "i32",
            ("long", None): "i64",
            ("float", None): "f32",
            ("double", None): "f64",
            ("long", "*"): "Vec<i64>",
            ("float", "*"): "Vec<f32>",
            ("boolean", "*"): "Vec<bool>",
            ("char", None): "String",
            ("char", "*"): "String",
            ("char", "20"): "String",
            ("char", "20*"): "String",
            ("char", "50x*"): "Vec<String>",
        }
        for (datatype, arraysize), expected in cases.items():
            with self.subTest(datatype=datatype, arraysize=arraysize):
                self.assertEqual(generate_code.rust_type(datatype, arraysize), expected)

    def test_unknown_types_are_not_guessed(self):
        for case in [("complex", None), (None, None), ("int", "3"), ("int", "2x*"), ("char", "5x5"), ("char", "")]:
            with self.subTest(case):
                self.assertIsNone(generate_code.rust_type(*case))


class AddTypesTest(unittest.TestCase):
    def schemas(self, *columns):
        return {"s": {"tables": {"t": {"columns": {name: {} for name in columns}}}}}

    def test_types_are_added(self):
        schemas = self.schemas("a", "b")
        generate_code.add_types(schemas, {("s.t", "a"): ("int", None), ("s.t", "b"): ("float", "*")})
        self.assertEqual(schemas["s"]["tables"]["t"]["columns"], {"a": {"type": "i32"}, "b": {"type": "Vec<f32>"}})

    def test_all_problems_are_reported_together(self):
        types = {("s.t", "b"): ("int", None), ("s.t", "c"): ("complex", "7")}
        with self.assertRaises(GaiaError) as raised:
            generate_code.add_types(self.schemas("a", "c"), types)
        self.assertEqual(
            str(raised.exception).splitlines(),
            [
                "3 columns cannot be generated, for example:",
                "s.t.a is only in tables.xml",
                "s.t.b is only in tap_schema.columns",
                "s.t.c has the unknown type 'complex' with arraysize '7'",
            ],
        )

    def test_no_columns_is_an_error(self):
        with self.assertRaisesRegex(GaiaError, "no columns"):
            generate_code.add_types({}, {})


class NameTest(unittest.TestCase):
    def test_modules(self):
        self.assertEqual(generate_code.module_name("gaia_source2"), "gaia_source2")
        for name in ["type", "gen", "Upper", "2mass", "a-b", "_a", "a.b", "", "a\n"]:
            with self.subTest(name), self.assertRaises(GaiaError):
                generate_code.module_name(name)

    def test_constants(self):
        for name, constant in {"ra": "RA", "Fe_H2": "FE_H2", '"size"': "SIZE", "type": "TYPE"}.items():
            with self.subTest(name):
                self.assertEqual(generate_code.constant_name(name), constant)
        for name in ['"size', 'size"', "2mass", "b-v", "a b", "", '""', "_a"]:
            with self.subTest(name), self.assertRaises(GaiaError):
                generate_code.constant_name(name)

    def test_types(self):
        cases = {
            "ra": "Ra",
            "phot_g_mean_mag": "PhotGMeanMag",
            "Fe_H2": "FeH2",
            "a__b_": "AB",
            "a_1_2": "A1_2",
            "a_12": "A12",
            '"size"': "Size",
            "type": "Type",
        }
        for name, expected in cases.items():
            with self.subTest(name):
                self.assertEqual(generate_code.type_name(name), expected)
        for name in ["2mass", "table", "SELF", "string", "vec_"]:
            with self.subTest(name), self.assertRaises(GaiaError):
                generate_code.type_name(name)


class DocumentationTest(unittest.TestCase):
    def test_markdown_is_escaped(self):
        cases = {
            "phot_g_mean_mag": "phot_g_mean_mag",
            "a_ _b": r"a\_ \_b",
            "x [1] *y* `z`": r"x \[1\] \*y\* \`z\`",
            "<b>|~": r"\<b\>\|\~",
            r"$\alpha$": r"$\\alpha$",
            "# 5 #": r"\# 5 #",
            "+ 5 + 5": r"\+ 5 + 5",
        }
        for text, expected in cases.items():
            with self.subTest(text):
                self.assertEqual(generate_code.escape_markdown(text), expected)

    def test_urls_become_links_without_the_punctuation_after_them(self):
        cases = {
            "See https://a.org/b_c_.": "See <https://a.org/b_c_>.",
            "(http://a.org/x?y=1&z=2)": "(<http://a.org/x?y=1&z=2>)",
            "https://a.org/, *": r"<https://a.org/>, \*",
        }
        for text, expected in cases.items():
            with self.subTest(text):
                self.assertEqual(generate_code.escape_markdown(text), expected)

    def test_paragraphs_and_lists_are_split(self):
        description = "\nFirst\n      line\n\n  \n    Second:\n  - one\n    more\n  - t*o\n\n"
        self.assertEqual(
            generate_code.description_paragraphs(description), ["First line", "Second:", "- one more", r"- t\*o"]
        )

    def test_dashes_within_text_are_no_list(self):
        self.assertEqual(generate_code.description_paragraphs("a - b\n-5 to 5"), ["a - b -5 to 5"])

    def test_paragraphs_are_separated_by_empty_comments(self):
        self.assertEqual(generate_code.doc_comment("///", ["a", "b"]), "/// a\n///\n/// b\n")


class CargoTomlTest(TestCase):
    def setUp(self):
        super().setUp()
        self.path = Path(self.enterContext(tempfile.TemporaryDirectory())) / "Cargo.toml"
        self.patch("CARGO_TOML_PATH", self.path)

    def test_only_the_generated_part_is_replaced(self):
        self.path.write_text(CARGO_TOML, encoding="utf-8")
        self.assertEqual(
            generate_code.generate_cargo_toml({"b": {}, "a": {}}), CARGO_TOML.replace("old = []\n", "a = []\nb = []\n")
        )

    def test_missing_comments_are_an_error(self):
        for missing in [generate_code.BEGIN_GENERATED, generate_code.END_GENERATED]:
            self.path.write_text(CARGO_TOML.replace(missing, ""), encoding="utf-8")
            with self.subTest(missing), self.assertRaisesRegex(GaiaError, "Cannot find the comments"):
                generate_code.generate_cargo_toml({})


class MainTest(TestCase):
    """Runs the whole script in a temporary folder, with only the archive replaced."""

    def setUp(self):
        super().setUp()
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.data = self.root / "src" / "data"
        self.patch("DATA_PATH", self.data)
        self.patch("CARGO_TOML_PATH", self.root / "Cargo.toml")
        (self.data / "old").mkdir(parents=True)
        (self.data / "old" / "mod.rs").write_text("old", encoding="utf-8")
        (self.root / "Cargo.toml").write_text(CARGO_TOML, encoding="utf-8")

    def run_main(self, xml=TABLES_XML, types=TYPES):
        def download(path, *_args, **_kwargs):
            return response(content=xml) if path == "tables" else types_answer(types)

        self.patch("download", download)
        generate_code.main()

    def files(self):
        return {
            path.relative_to(self.root).as_posix(): path.read_text(encoding="utf-8")
            for path in self.root.rglob("*")
            if path.is_file()
        }

    def test_all_files_are_replaced(self):
        self.run_main()
        files = self.files()
        self.assertEqual(
            sorted(files),
            [
                "Cargo.toml",
                "src/data/alpha/mod.rs",
                "src/data/alpha/t.rs",
                "src/data/mod.rs",
                "src/data/zeta/empty_descriptions.rs",
                "src/data/zeta/mod.rs",
                "src/data/zeta/stars.rs",
            ],
        )
        self.assertIn("generated\nalpha = []\nzeta = []\n# end", files["Cargo.toml"])
        self.assertTrue(
            files["src/data/mod.rs"].endswith(
                '\n\n#[cfg(feature = "alpha")]\npub mod alpha;\n#[cfg(feature = "zeta")]\npub mod zeta;\n'
            )
        )
        self.assertEqual(
            files["src/data/zeta/mod.rs"],
            generate_code.HEADER + "//! Data release Z\n\npub mod empty_descriptions;\npub mod stars;\n",
        )

    def test_a_table_is_generated(self):
        self.run_main()
        self.assertEqual(
            self.files()["src/data/zeta/stars.rs"],
            generate_code.HEADER
            + """//! All the stars

/// Marks the columns and queries of the table `zeta.stars`.
pub struct Table;

impl crate::Table for Table {
const NAME: &'static str = "zeta.stars";
}

/// Starts a query of the table `zeta.stars`.
pub fn query() -> crate::Query<Table> {
crate::Query::new()
}

/// The column `flux`. (No further description available)
///
/// Unit: e- s\\*\\*-1
///
/// Type: `Vec<f32>`
pub const FLUX: crate::Column<Flux> = crate::Column::new();

/// Identifies the column [`FLUX`](const@FLUX).
pub enum Flux {}

impl crate::ColumnSpec for Flux {
type Table = Table;
type Value = Vec<f32>;
const NAME: &'static str = "flux";
}

/// Right ascension
///
/// Unit: deg
///
/// Type: `f64`
pub const RA: crate::Column<Ra> = crate::Column::new();

/// Identifies the column [`RA`](const@RA).
pub enum Ra {}

impl crate::ColumnSpec for Ra {
type Table = Table;
type Value = f64;
const NAME: &'static str = "ra";
}

/// The column `"size"`. (No further description available)
///
/// Type: `i32`
pub const SIZE: crate::Column<Size> = crate::Column::new();

/// Identifies the column [`SIZE`](const@SIZE).
pub enum Size {}

impl crate::ColumnSpec for Size {
type Table = Table;
type Value = i32;
const NAME: &'static str = "\\"size\\"";
}
""",
        )

    def test_the_order_of_the_archive_does_not_matter(self):
        self.run_main()
        expected = self.files()
        first, second, rest = TABLES_XML.split("<column>", 2)
        swapped_columns = "<column>".join([first, rest.split("\n", 1)[0] + "\n", second + rest.split("\n", 1)[1]])
        self.assertNotEqual(swapped_columns, TABLES_XML)
        self.run_main(swapped_columns, TYPES[::-1])
        self.assertEqual(self.files(), expected)

    def test_a_failure_changes_nothing(self):
        before = self.files()
        cases = {
            "missing type": (TABLES_XML, TYPES[1:]),
            "unknown type": (TABLES_XML, [["zeta.stars", "ra", "complex", None], *TYPES[1:]]),
            "invalid module name": (
                TABLES_XML.replace("alpha", "type"),
                [*TYPES[:-1], ["type.t", "id", "long", None]],
            ),
            "constants that differ only in case": (
                TABLES_XML.replace("<name>flux</name>", "<name>RA</name>"),
                [*TYPES[:2], ["zeta.stars", "RA", "float", None], *TYPES[3:]],
            ),
            "types that differ only in underscores": (
                TABLES_XML.replace("<name>flux</name>", "<name>r_a</name>").replace("<name>ra</name>", "<name>r__a</name>"),
                [["zeta.stars", "r__a", "double", None], TYPES[1], ["zeta.stars", "r_a", "float", None], *TYPES[3:]],
            ),
        }
        for name, (xml, types) in cases.items():
            with self.subTest(name):
                with self.assertRaises(GaiaError):
                    self.run_main(xml, types)
                self.assertEqual(self.files(), before)


if __name__ == "__main__":
    unittest.main()
