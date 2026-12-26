# Third-party code in this repository

Libraries that Cargo and npm download keep their own licences; this list covers
code and data that are copied into the repository.

| What | Where | Licence |
|---|---|---|
| [Signalsmith Stretch](https://github.com/Signalsmith-Audio/signalsmith-stretch) and Signalsmith Linear | `crates/stretch-sys/vendor` | MIT |
| OneLibrary database schema from [rbox](https://crates.io/crates/rbox) | `crates/rekordbox/src/onelib_schema.sql` | GPL-3.0-only |
| Rekordbox test export from [rekordcrate](https://github.com/Holzhaus/rekordcrate) | `crates/rekordbox/tests/fixtures/demo_tracks` | MPL-2.0 |

Mixxx controller mappings are not included. They can be loaded by the user and are
licensed by their authors, mostly under GPL-2.0-or-later.

Rekordbox and CDJ are trademarks of AlphaTheta Corporation, which has no connection
with this project.
