# Licenses

Chronon's own code uses the MIT license. You can use, modify, and distribute
that code under the MIT terms. Dependencies and adapted source retain their
own licenses.

## License documents

Release archives and Python wheels include the MIT license, third-party
notices, and the `LICENSES` directory. The documentation site provides the
same documents:

- [Chronon's MIT license](https://hudson-trading.github.io/chronon/LICENSE)
- [Third-party notices](https://hudson-trading.github.io/chronon/THIRD_PARTY_NOTICES.txt)
- [Dependency licenses and source downloads](https://hudson-trading.github.io/chronon/LICENSES/dependencies.txt)
- [CPython license](https://hudson-trading.github.io/chronon/LICENSES/CPython.txt)
- [Inferno CDDL license](https://hudson-trading.github.io/chronon/LICENSES/Inferno.txt)
- [Rust standard-library notices](https://hudson-trading.github.io/chronon/LICENSES/Rust-stdlib.html)
- [musl notices](https://hudson-trading.github.io/chronon/LICENSES/musl.txt)

The [repository](https://github.com/hudson-trading/chronon/tree/main/LICENSES)
also contains these documents. For a specific release, use the documents
inside its archive. The website follows the current `main` branch.

## Source access

The CLI includes three dependencies with source-access requirements:

| Component | License | Exact source archive |
| --- | --- | --- |
| Inferno 0.12.6 | CDDL-1.0 | [Download source](https://static.crates.io/crates/inferno/inferno-0.12.6.crate) |
| colored 2.2.0 | MPL-2.0 | [Download source](https://static.crates.io/crates/colored/colored-2.2.0.crate) |
| option-ext 0.2.0 | MPL-2.0 | [Download source](https://static.crates.io/crates/option-ext/option-ext-0.2.0.crate) |

The Python extension includes `option-ext`. Chronon uses these packages
without source modifications. Each source download is a gzip-compressed tar
archive with the original license. The dependency inventory links to source
archives for the other packages.

The CDDL and MPL terms apply to the covered components. They do not require
all of Chronon's own code to use the same license.

## Flamegraphs and adapted source

The documentation flamegraphs contain Inferno JavaScript under CDDL-1.0.
The third-party notices identify the source and license for those scripts.

Retain the Inferno notice and CDDL license with redistributed flamegraph SVGs.
Retain the applicable notices with any redistributed dependencies or adapted
source.

CPython adaptations and the pprof, Pyroscope, and Perfetto schema adaptations
have separate entries in the third-party notices.

## License references

- [MIT license](https://opensource.org/license/mit)
- [CDDL-1.0](https://opensource.org/license/CDDL-1.0)
- [MPL-2.0](https://www.mozilla.org/en-US/MPL/2.0/)
- [Apache-2.0](https://www.apache.org/licenses/LICENSE-2.0)
- [Python license](https://docs.python.org/3/license.html)
