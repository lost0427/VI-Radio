#!/usr/bin/env bash
set -euo pipefail
# The upstream shader build step only runs on Windows hosts. Supply the same
# release shader constants before compiling its renderer on a WSL host.
if [[ ${CARGO_PKG_NAME:-} == gpui-pre-windows && -n ${OUT_DIR:-} && -f "$CARGO_MANIFEST_DIR/src/shaders.hlsl" ]]; then
    shader=$(wslpath -w "$CARGO_MANIFEST_DIR/src/shaders.hlsl")
    bindings="$OUT_DIR/shaders_bytes.rs"
    for module in quad opaque_quad shadow path_tile underline monochrome_sprite subpixel_sprite polychrome_sprite; do
        for stage in vertex fragment; do
            profile=vs_4_1
            [[ $stage == vertex ]] || profile=ps_4_1
            entry="${module}_${stage}"
            "$VI_FXC" /nologo /O3 /T "$profile" /E "$entry" /Fo "$(wslpath -w "$OUT_DIR/$entry.cso")" "$shader" >&2
            printf 'const %s_BYTES: &[u8] = include_bytes!("%s.cso");\n' "${entry^^}" "$entry"
        done
    done > "$bindings"
fi
exec "$@"
