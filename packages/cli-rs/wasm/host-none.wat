;; The host that offers nothing beyond WASI: every `astryx_host` request
;; answers -1 ("not offered"), so the CLI runs as on a machine with no
;; network that cannot start other programs. Runtimes that cannot add host
;; functions of their own link it in before the CLI, for example:
;;   wasmtime run --preload astryx_host=host-none.wat ... astryx.wasm
(module
  (func (export "request") (param i32 i32 i32 i32) (result i32)
    i32.const -1)
  (func (export "take") (param i32 i32)))
