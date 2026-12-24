# Drawings saved by Visio

The tests in [`visio_files.rs`](../../visio_files.rs) compare what Rosoom draws with the XML in these files. All of them name Microsoft Visio as the program that wrote them. They are used by tests only and are not part of the app.

| File | Original | From, license | SHA-256 of the original |
| --- | --- | --- | --- |
| `title-and-star.vsdx` | [`test.vsdx`](https://github.com/apache/poi/blob/a621a6d00469a75ebd3d4bf25567c5422f2ae93f/test-data/diagram/test.vsdx) | Apache POI, Apache-2.0 | `558c09c518848c98a815c9684f511d5260585fa0c893f2d570b6284d6a9b29a8` |
| `router.vsdx` | [`test_text_extraction.vsdx`](https://github.com/apache/poi/blob/a621a6d00469a75ebd3d4bf25567c5422f2ae93f/test-data/diagram/test_text_extraction.vsdx) | Apache POI, Apache-2.0 | `5a5117a6c41313a6e7253689d7ae09c7e46bfbb958a670f60f7f5d0bbaef27f9` |
| `groups.vsdx` | [`test2.vsdx`](https://github.com/dave-howard/vsdx/blob/6703e6c2c906bea4051f43525ec9af9dcf735c13/tests/test2.vsdx) | vsdx, BSD-3-Clause | `ab55753a047e7bb4fb0fbbcce9d6a826432784c85dc50e97247b6f6e7bb09180` |
| `houses.vsdx` | [`test3_house.vsdx`](https://github.com/dave-howard/vsdx/blob/6703e6c2c906bea4051f43525ec9af9dcf735c13/tests/test3_house.vsdx) | vsdx, BSD-3-Clause | `e454217e49d1ec2aaa7c9b8f38b148ffc0d028ce44ba096fe3386e9894b1775f` |
| `connectors.vsdx` | [`test4_connectors.vsdx`](https://github.com/dave-howard/vsdx/blob/6703e6c2c906bea4051f43525ec9af9dcf735c13/tests/test4_connectors.vsdx) | vsdx, BSD-3-Clause | `6c0f92fe2ba10e2323609ee97391dd17f5e1fd3cefdcdfb726a5ef7d5ca6a566` |
| `labeled-lines.vsdx` | [`test9_rect_and_line.vsdx`](https://github.com/dave-howard/vsdx/blob/6703e6c2c906bea4051f43525ec9af9dcf735c13/tests/test9_rect_and_line.vsdx) | vsdx, BSD-3-Clause | `0b5a8b9732cc5d15b04d727c02684490196a995c99f1035033e3458fb7acdb3f` |
| `nested-groups.vsdx` | [`test10_nested_shapes.vsdx`](https://github.com/dave-howard/vsdx/blob/6703e6c2c906bea4051f43525ec9af9dcf735c13/tests/test10_nested_shapes.vsdx) | vsdx, BSD-3-Clause | `1490324d44fb384c450d2bb8f4e461d668b1a389c63362665cdbf7bd9fbf42c0` |
| `turned.vsdx` | [`test11_rotate.vsdx`](https://github.com/dave-howard/vsdx/blob/6703e6c2c906bea4051f43525ec9af9dcf735c13/tests/test11_rotate.vsdx) | vsdx, BSD-3-Clause | `58b62cfa72ddcbefd7c78eccc8ae780e0b17bb0c9e4d6e3143e92a71430c6aa2` |

**Changed here:** the names of people, companies and templates in `docProps/core.xml` and `docProps/app.xml` are blank, and the package is compressed again. Every other part has the same bytes as in the original.

Licenses: [Apache POI](LICENSE-apache-poi) with its [notice](NOTICE-apache-poi), and [vsdx](LICENSE-vsdx). Of the notice, only the part that is about these files is kept.
