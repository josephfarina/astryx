# Vendored crates

## boa_engine 0.22.0

Source: the `boa_engine` 0.22.0 crate as published (license: Unlicense OR
MIT; see `boa_engine/LICENSE-MIT` and `boa_engine/LICENSE-UNLICENSE`). Wired
in with `[patch.crates-io]` in `../Cargo.toml`.

Why: the clone's output must match Node's byte for byte, and user code run in
the engine can surface engine error messages. These patches make Boa's
runtime errors read as V8 words them. `src/js/testdata/runtime.json` (recorded
from Node by `src/js/testdata/runtime-oracle.mjs`) checks them.

Patches (all marked by a reference to `crate::v8_messages` or `v8_names`):

- `src/v8_messages.rs` (new): V8 message builders.
- `src/bytecompiler/v8_names.rs` (new): prints an expression as V8 prints it
  in error messages (`o.a.b`, `a.b(...).c`, `o[k]`, `(intermediate value)`),
  and builds message templates for call, `new`, iteration and destructuring
  sites. The compiler records them per instruction (`ByteCompiler::v8_names`
  → `CodeBlock::v8_names`, keyed by the bytecode position after the
  instruction).
- `bytecompiler/mod.rs`, `expression/mod.rs`, `statement/loop.rs`,
  `declaration/declaration_pattern.rs`: record templates at calls, `new`,
  tagged templates, optional-chain calls, `for…of`, array and call spread,
  object and array patterns.
- `vm/code_block.rs`: `v8_names` field and `v8_message` lookup.
- `vm/opcode/call`, `vm/opcode/new`: non-callable / non-constructor values
  throw "x is not a function" / "x is not a constructor".
- `vm/opcode/iteration/get.rs`, `builtins/iterable/mod.rs`: "x is not
  iterable" (and V8's builtin form).
- `vm/opcode/value/mod.rs`: "Cannot destructure property 'a' of 'x' as it is
  undefined."
- `vm/opcode/get/property.rs`, `vm/opcode/set/property.rs`: "Cannot read /
  set properties of undefined (reading 'x')"; strict failed sets ("Cannot
  assign to read only property …", "Cannot add property …").
- `value/mod.rs`: "Cannot convert undefined or null to object", symbol to
  string.
- `vm/opcode/get/name.rs`: TDZ reads ("Cannot access 'x' before
  initialization").
- `vm/opcode/set/name.rs`: "Assignment to constant variable."
- `vm/mod.rs`: stack/recursion limits throw a catchable RangeError "Maximum
  call stack size exceeded" (V8 behavior) instead of an uncatchable engine
  error.
- `vm/opcode/binary_ops/mod.rs`, `value/operations.rs`: `in` / `instanceof`
  / BigInt mixing wording.
- `builtins/array`, `builtins/map`, `builtins/set`: non-callable callbacks
  ("number 5 is not a function"), "Invalid array length", reduce of empty
  array.
- `builtins/json/mod.rs`: "Converting circular structure to JSON" with V8's
  path lines; BigInt serialization.
- `builtins/regexp/mod.rs`: "Invalid regular expression: /p/f: reason" and
  invalid flags.
- `module/source.rs` (bug fix): module linking and execution restore the
  VM value stack to its length before the module frame. A host function
  (`require` of an ES module) can link and run a module while script has a
  call pending; the leftover module frame values shifted that call's
  arguments ("h is not a function" in `h(require('./x.mjs'))`).
- `builtins/bigint`, `builtins/number`, `builtins/string`, `builtins/uri`,
  `builtins/object`, `builtins/function`, `builtins/weak_map`,
  `builtins/weak_set`, `object/operations.rs`: assorted V8 wordings
  (BigInt from a fraction, radix, repeat count, URI malformed,
  setPrototypeOf, class constructor call, weak keys, private members,
  defineProperty).

- `module/mod.rs`: `Module::from_unanalyzed` makes a module from a parse
  that ran on another thread with its own interner (its symbols move to the
  context's interner, then the scope analysis runs), and `Module::requests`
  lists a module's static import requests; `script.rs`:
  `Script::from_unanalyzed`, the same for a script; `context/mod.rs`:
  `next_parser_identifier` and `is_strict` are public. Used by
  `src/js/prefetch.rs`.
- Lazy compilation (`bytecompiler/function.rs` `LazyFunction`,
  `FunctionCompiler::compile_or_defer`; `vm/code_block.rs` `lazy`,
  `compiled`, `CodeBlock::for_call`; `builtins/function/mod.rs` calls and
  constructs through `for_call`): a function of a module or script compiles
  on its first call, not when the module links. The module and script keep
  their AST (`module/source.rs`, `script.rs`: held in an `Rc`) for it. The
  stub code block carries what a function object reads before a call
  (name, length, flags, source text); `for_call` asserts the compiled code
  block agrees. Class elements and `eval`/`Function` code still compile at
  once.

- `object/property_map.rs`, `object/internal_methods/mod.rs`: recent
  insert transitions of shared shapes are remembered (a small table by
  shape and key); `OrdinaryDefineOwnProperty` of a complete data descriptor
  for a property an ordinary extensible object lacks applies a remembered
  transition directly, skipping three lookups by key.
- `builtins/iterable/mod.rs`, `builtins/array/array_iterator.rs`,
  `builtins/object/for_in_iterator.rs`, `native_function/mod.rs`,
  `vm/opcode/iteration/iterator.rs`: an iterator record whose `next` is the
  builtin array or `for…in` iterator step steps it directly, without making
  the result object nobody can see (made on demand if bytecode asks for
  it); a record no longer allocates a placeholder result object.
  `for…in` stops at a last prototype with no enumerable own property
  (`Object.prototype`) without listing its keys.

- `vm/inline_cache/mod.rs`, `vm/opcode/get/property.rs`,
  `object/shape/unique_shape.rs`, `object/shape/mod.rs`: a property-name
  read that finds the property absent remembers the prototype chain it
  searched (each object's shape and the shape's version; a unique shape
  now counts its in-place changes). The next read at that site whose
  chain has the same shapes at the same versions, all with ordinary
  lookups, gives `undefined` without searching.
- `object/operations.rs`: `SetIntegrityLevel` (freeze, seal) of an
  ordinary object without indexed properties sets the attributes on its
  shape at once; `object/jsobject.rs`: `ToPropertyDescriptor` of a plain
  descriptor object reads its fields off the shapes (a prototype without
  the six fields is remembered by shape and version);
  `object/internal_methods/mod.rs`: the remembered-insert path also takes
  incomplete data descriptors, defaulted as step 2.c defaults them;
  `vm/opcode/get/property.rs`: computed reads (`o[k]`) of string and
  symbol keys, and named reads at megamorphic sites, read data properties
  off the shapes down an all-ordinary chain. Each falls back to the general
  path for accessors and exotic objects.
- `environments/runtime/declarative/function.rs`: a function environment's
  deletable/deleted binding lists start empty (an index past their end
  reads `false`, which every compiled binding is) and its slots are stored
  inline: two to three fewer allocations per call of a function with
  captured bindings.
- `vm/opcode/set/property.rs`: a computed write (`o[k] = v`) of a string
  or symbol key, or a named write at a megamorphic site, to a writable own
  data property of an ordinary object (itself the receiver) replaces the
  value directly; anything else takes the general path.
- `vm/inline_cache/mod.rs`, `object/shape/*.rs`: an inline cache hit
  compares the cached weak shape's pointer with the object's shape
  (`WeakGc::points_to`, see boa_gc) instead of upgrading each entry.
- `value/equality.rs`, `value/inner/*.rs`: `===` answers from the bits
  when both operands have the same bits (the same pointer or immediate:
  equal unless NaN) or are two objects (equal only when the same), without
  cloning the operands.
- `value/operations.rs`: string `+` concatenates through
  `JsString::concat_strings` (a rope for long results, see boa_string);
  `context/intrinsics.rs`, `builtins/object/for_in_iterator.rs`: every
  `for…in` iterator shares one `next` function (no script can reach it).
- `bytecompiler/expression/object_literal.rs`: in a literal that starts
  with a spread, for the properties with literal names up to the first
  computed name or spread, as V8 defines them: one that a later property of
  the same name overrides is not defined (its value is still evaluated), and
  the getters and setters are defined after the run's other properties (so
  `Object.keys` lists them last in that run).

## boa_ast 0.22.0

Source: the `boa_ast` 0.22.0 crate as published (Unlicense OR MIT). Patches:

- `src/source.rs`: `Module::remap_symbols` and `Script::remap_symbols`
  replace every symbol (for `from_unanalyzed`).
- `src/operations/mod.rs`: `VarScopedDeclaration` borrows its declarations
  instead of cloning them (each function's declaration instantiation
  cloned every nested function declaration; lazy compilation also needs
  the compiled nodes to be the AST's own).

- `src/scope.rs`: each scope keeps a name → position index of its bindings
  (`Inner::names`, kept in step with the append-only binding list), so
  binding lookups no longer scan the scope. Large single-scope programs
  (typescript.js) compiled 3.6x faster; results are unchanged.

## boa_parser 0.22.0

Source: the `boa_parser` 0.22.0 crate as published (Unlicense OR MIT).
Patches (speed only; results unchanged):

- `src/lexer/identifier.rs`: ASCII fast path for identifier characters (the
  Unicode set lookup ran for every character).
- `src/parser/expression/primary/mod.rs`: a parenthesized expression moves
  its inner expression instead of cloning it (deep clones of large function
  bodies in `(function () { … })` dominated parse time).
- `src/source/utf8.rs`: the input is read in 8 KiB chunks, not one byte per
  read; `src/lexer/cursor.rs`: dropping a peeked character skips the array
  rotate when it is the only one.
- `src/parser/mod.rs`: `Parser::parse_module_unanalyzed` and
  `analyze_module_scope` (and the script pair) split
  `parse_module_with_source` in two, so the parse can run on a worker
  thread.

## boa_gc (continued)

- `src/pointers/weak.rs`: `WeakGc::points_to`, whether a weak pointer
  points to a given live `Gc`, read without upgrading (a collection that
  frees the target clears the weak pointer, so a match means the same
  live allocation).

## boa_string 0.22.0

Source: the `boa_string` 0.22.0 crate as published (Unlicense OR MIT). Patch:

- `src/vtable/rope.rs` (new), `src/lib.rs`, `src/display.rs`: a rope string
  kind. `JsString::concat_strings` returns one for a result of 256 code
  units or more: the two halves are kept and copied into one flat string
  when the characters are first read, then let go. Building a string piece
  by piece (`s += part`, as React's server renderer does) copied the whole
  string at each step. Dropping a long chain of ropes does not recurse.

## boa_gc 0.22.0

Source: the `boa_gc` 0.22.0 crate as published (Unlicense OR MIT). Patch:

- `src/lib.rs`: a collection starts when the heap reaches three times what
  the last collection kept (it was 1.4 times). Each collection marks the
  whole heap, so rarer collections cut the marking work per allocated byte
  by more than half (the theme editor's catalog render spent a fifth of its
  time collecting). Collection timing is not observable from scripts beyond
  `WeakRef` and `FinalizationRegistry`, whose timing is unspecified.

## zlib (Node v24.22.1's bundled copy)

Source: `deps/zlib` of the Node v24.22.1 source tarball
(`node-v24.22.1.tar.gz` from nodejs.org, SHA-256
`001773d9bd53fbd27a25efd42aa6a9693ebfe500998ca9bec635e9b6ee79bc91`). This is
Chromium's zlib, version `1.3.2.1-motley` (license: Zlib; see
`zlib/LICENSE`). Files are copied unchanged.

Why: `integration verify` reports `npm pack`'s gzip size. Chromium's deflate
hashes and matches differently from canonical zlib, so only the same code
gives the same compressed size. `build.rs` builds it with the cc crate, with
the defines and SIMD sources of Node's `deps/zlib/zlib.gyp` (SIMD on Linux
x64, the portable `CPU_NO_SIMD` path elsewhere; both emit the same deflate
stream). `src/zlib.rs` wraps it.

Kept: only the sources the crate's raw deflate and inflate build needs (the
`gz*`, `compress`, `uncompr` and `infback` entry points, tests, docs, minizip
and Chromium's C++ helpers are left out). To update, copy the same file list
from the new Node's `deps/zlib` and re-check `zlib.gyp`.
