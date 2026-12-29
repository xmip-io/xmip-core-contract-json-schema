# xmip-core-contract-json-schema

The JSON (JavaScript Object Notation) content contract, a technology of
[xmip-core-contract](https://github.com/xmip-io/xmip-core-contract).

Two claims. **Well-formedness is a given**: every Stream this contract sees is
parsed, and a Stream that is not JSON fails with the line and column.
**Conformance once a schema is bound**: every Stream is validated against
that schema, and each departure is reported with the JSON Pointer of where
it happened and the keyword that refused it.

## What is read

The whole of JSON Schema 2020-12, the newest release, and of 2019-09, draft-07,
draft-06 and draft-04, each as the schema's own `$schema` names it; one that
names none is read as 2020-12. Every keyword that validates is held, every
`format` a release defines is asserted, and `$id`, `$anchor`, `$dynamicRef` and
the rest of how one schema names another work as the release says
(`src/schema.rs`, `src/resource.rs`, `src/dialect.rs`). A keyword no release
defines is ignored, as the specification requires.

A schema is compiled once, when it is bound: every keyword read, every `$ref`
resolved, every `pattern` compiled. A Stream is held to that tree
(`src/check.rs`) without reading the schema again. The pointer is RFC 6901's,
the empty pointer for the whole document, and is spelled only for an issue
raised. The TOON (Token-Oriented Object Notation) contract holds its documents to
the same compiled schema.

**Refused when bound, never at a Message**, and by name:

- a schema that is none: it is held to its release's own meta-schema, which is
  built in, so nothing is fetched;
- a `$ref` that lands nowhere, or in another document: no file beside a schema
  is read yet;
- a `$schema` that is none of the five;
- a `pattern` with a look-ahead, a look-behind or a back-reference. A pattern
  is an ECMA-262 (the JavaScript standard's) expression, run by an automaton
  that reads a text once, so no Stream can stall a Location (`src/pattern.rs`);
- a schema that would never be done (below).

**Two things to know.** A number of more than 64 bits, or of more than 17
digits, is compared as a binary fraction, so two that differ only past that are
the same. `contentEncoding`, `contentMediaType` and `contentSchema` describe a
text and are not held to it, as the specification has them.

## A schema that never ends

It is refused when it is bound (`src/chain.rs`). `$ref`, `allOf`, `anyOf`,
`oneOf`, `not` and every other keyword that holds the same place in the instance
to another schema are followed; where they come back round without descending, as
`{"$ref": "#"}` does, the refusal names the `$ref` that closes the cycle, and a
chain of them longer than 512 schemas is refused too. The compiler works from a
list, not by recursion, so a long schema is read in the same stack as a short
one. A check is bounded as well: at most 512 schemas deep, and at most the
schema's size times the Stream's bytes plus one steps, so a schema that holds one
place to the same schemas over and over, doubling at each level, stops. Past
either bound the check ends with one issue coded `bound`, at the place it stopped
(ADR-0042, amendment 2026-11-19).

## The declaration

`src/declaration.rs`: `SETTINGS`, `reference`, the path of the JSON Schema
documents are held to, and `NAME`, `json-schema`, the word a Validate step's
`format` names it by ([Adding a
contract](../doc/adding-a-contract.md#the-declaration)).

## Verification

`tests/official` runs the JSON Schema organization's own test suite, required and
optional tests, over all five releases, 9152 tests; the few answered otherwise
are listed there with the reason, and one that comes to agree fails until it is
taken off the list. `tests/official/suite/README.md` says which version it is.

The included workflow is manual-only and calls the versioned shared workflow at
`xmip-io/.github@v1`.
