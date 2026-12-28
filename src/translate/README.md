# Translation engine

`bergamot-translator.js` and `bergamot-translator.wasm.gz` are Mozilla's translation engine, the one
Firefox uses. They are unchanged and under the [Mozilla Public License 2.0](https://mozilla.org/MPL/2.0/).

- Source: <https://github.com/mozilla/translations>, engine 4.0 (v0.6.0, revision `1de4a085d3a7afb625c51a60aabb5ad298e4059f`)
- The script comes from `toolkit/components/translations/bergamot-translator/` in the Firefox repository.
- SHA-256 of the unpacked `.wasm`: `f38ef807636a7c994afedaab7ff8ffe0d590d21897f05139f747b80fd7bbe926`

`languages.json` has the size in bytes of the models from and to English, for the question before a
download. The models themselves are not part of Zivar. It gets them from Mozilla when they are needed.
