// Resume the WebAudio context on the first user gesture (browser autoplay policy).
(function () {
    var NativeAudioContext = window.AudioContext || window.webkitAudioContext;
    if (!NativeAudioContext) return;

    var contexts = [];

    function resumeAll() {
        contexts.forEach(function (ctx) {
            if (ctx && ctx.state === "suspended") {
                ctx.resume();
            }
        });
    }

    ["keydown", "pointerdown", "touchstart"].forEach(function (type) {
        window.addEventListener(type, resumeAll, true);
    });

    function WrappedAudioContext(options) {
        var ctx = new NativeAudioContext(options);
        contexts.push(ctx);
        return ctx;
    }
    WrappedAudioContext.prototype = NativeAudioContext.prototype;

    window.AudioContext = WrappedAudioContext;
    if (window.webkitAudioContext) {
        window.webkitAudioContext = WrappedAudioContext;
    }
})();

// Monokrom — prevent browser from intercepting app hotkeys.
// gl.js is patched to map MetaLeft/MetaRight to LeftSuper/RightSuper,
// so Cmd key events flow to miniquad naturally. We just need to block
// the browser's default actions (Save Page, Open File, New Window, etc).
var _mkr_macos = /Mac|iPhone|iPad|iPod/.test(navigator.platform);

// sapp keycode for Escape (matches gl.js into_sapp_keycode).
var _MKR_SAPP_ESCAPE = 256;

function _mkr_sapp_modifiers(e) {
    var m = 0;
    if (e.shiftKey) m |= 1;
    if (e.ctrlKey)  m |= 2;
    if (e.altKey)   m |= 4;
    if (e.metaKey)  m |= 8;
    return m;
}

// Forward Escape directly to miniquad from the document level. Firefox blurs
// the focused element on Esc (even with preventDefault), which would leave
// canvas.onkeydown deaf to subsequent presses. stopPropagation avoids double
// dispatch when the canvas is still focused.
// The browser reserves Esc to exit iframe fullscreen (such as itch.io's
// fullscreen button), so Backquote (`) is an alias for Escape on web.
function _mkr_is_escape(e) {
    return e.key === "Escape" || e.code === "Backquote";
}

document.addEventListener("keydown", function (e) {
    if (_mkr_is_escape(e)) {
        e.preventDefault();
        e.stopPropagation();
        if (typeof wasm_exports !== "undefined" && wasm_exports) {
            wasm_exports.key_down(_MKR_SAPP_ESCAPE, _mkr_sapp_modifiers(e), e.repeat);
        }
        return;
    }
    // Alt+key: block OS special char insertion for app shortcuts
    if (e.altKey) {
        var k = e.key.toLowerCase();
        if ("sonzyxcvafrdib".indexOf(k) !== -1) {
            e.preventDefault();
        }
        // Alt+arrows: block browser back/forward; Alt+Del/Bksp: block browser actions
        if (e.key === "ArrowUp" || e.key === "ArrowDown" ||
            e.key === "ArrowLeft" || e.key === "ArrowRight" ||
            e.key === "Delete" || e.key === "Backspace") {
            e.preventDefault();
        }
    }
    // Cmd/Ctrl+arrows: block browser scroll-to-top/bottom
    var mod = _mkr_macos ? e.metaKey : e.ctrlKey;
    if (mod) {
        if (e.key === "ArrowUp" || e.key === "ArrowDown" ||
            e.key === "ArrowLeft" || e.key === "ArrowRight") {
            e.preventDefault();
        }
    }
}, true);

document.addEventListener("keyup", function (e) {
    if (_mkr_is_escape(e)) {
        e.stopPropagation();
        if (typeof wasm_exports !== "undefined" && wasm_exports) {
            wasm_exports.key_up(_MKR_SAPP_ESCAPE, _mkr_sapp_modifiers(e));
        }
    }
}, true);

// When the browser steals focus (e.g. Cmd+S "Save Page" dialog), modifier
// key-up events are lost, leaving miniquad's is_key_down stuck. Dispatch
// synthetic keyups on the canvas so gl.js clears the key state.
window.addEventListener("blur", function () {
    var canvas = document.querySelector("canvas");
    if (!canvas) return;
    [["MetaLeft", "Meta"], ["MetaRight", "Meta"],
     ["ControlLeft", "Control"], ["ControlRight", "Control"]].forEach(function (pair) {
        canvas.dispatchEvent(new KeyboardEvent("keyup", {
            code: pair[0], key: pair[1], bubbles: false
        }));
    });
});

var _mkrRuntimePromise = null;

function _mkrArrayBufferToBase64(buffer) {
    var bytes = new Uint8Array(buffer);
    var chunkSize = 0x8000;
    var parts = [];
    for (var i = 0; i < bytes.length; i += chunkSize) {
        parts.push(String.fromCharCode.apply(null, bytes.subarray(i, i + chunkSize)));
    }
    return btoa(parts.join(""));
}

function _mkrLoadRuntimeAssets() {
    if (_mkrRuntimePromise === null) {
        var base = document.baseURI;
        var scriptNames = Array.prototype.map.call(
            document.querySelectorAll("script[src]"),
            function (script) {
                return script.getAttribute("src");
            }
        );
        var requests = scriptNames.map(function (name) {
            return fetch(new URL(name, base).href).then(function (response) {
                if (!response.ok) {
                    throw new Error("failed to load " + name + ": " + response.status);
                }
                return response.text();
            });
        });
        requests.push(
            fetch(new URL("monokrom.wasm", base).href)
                .then(function (response) {
                    if (!response.ok) {
                        throw new Error("failed to load monokrom.wasm: " + response.status);
                    }
                    return response.arrayBuffer();
                })
                .then(_mkrArrayBufferToBase64)
        );
        _mkrRuntimePromise = Promise.all(requests)
            .then(function (results) {
                return {
                    scripts: results.slice(0, scriptNames.length),
                    wasmBase64: results[scriptNames.length]
                };
            })
            .catch(function (err) {
                _mkrRuntimePromise = null;
                throw err;
            });
    }
    return _mkrRuntimePromise;
}

function _mkrInlineScript(code) {
    return code.replace(/<\/script/gi, "<\\/script");
}

function _mkrTriggerDownload(name, content, type) {
    var blob = new Blob([content], { type: type });
    var a = document.createElement("a");
    a.href = URL.createObjectURL(blob);
    a.download = name;
    document.body.appendChild(a);
    a.click();
    document.body.removeChild(a);
    URL.revokeObjectURL(a.href);
}

function _mkrEscapeJsString(s) {
    return s
        .replace(/\\/g, "\\\\")
        .replace(/"/g, '\\"')
        .replace(/\n/g, "\\n")
        .replace(/\r/g, "\\r")
        .replace(/</g, "\\x3c");
}

function _mkrEscapeHtml(s) {
    return s
        .replace(/&/g, "&amp;")
        .replace(/</g, "&lt;")
        .replace(/>/g, "&gt;")
        .replace(/"/g, "&quot;")
        .replace(/'/g, "&#39;");
}

function _mkrCompleteSave(status, name) {
    if (
        typeof wasm_exports === "undefined" ||
        !wasm_exports ||
        !wasm_exports.monokrom_save_complete
    ) {
        return;
    }
    wasm_exports.monokrom_save_complete(status, js_object(name || ""));
}

function _mkrShowSavePicker(suggestedName, description, mime, extension) {
    if (typeof window.showSaveFilePicker !== "function") {
        return null;
    }
    try {
        var types = [{ description: description, accept: {} }];
        types[0].accept[mime] = [extension];
        return window.showSaveFilePicker({
            suggestedName: suggestedName,
            types: types
        });
    } catch (err) {
        return Promise.reject(err);
    }
}

async function _mkrWriteFileHandle(handle, content) {
    var writable = await handle.createWritable();
    await writable.write(content);
    await writable.close();
}

function _mkrBuildExportHtml(template, assets, filename) {
    var scripts = "";
    for (var i = 0; i < assets.scripts.length; i++) {
        scripts += "    <script>" + _mkrInlineScript(assets.scripts[i]) + "<" + "/script>\n";
    }
    var stem = filename.replace(/\.html$/i, "");
    var escapedStem = _mkrEscapeJsString(stem);
    var title = _mkrEscapeHtml(stem);
    return template.replace(
        /<!--MKR_RUNTIME_SCRIPTS-->|__MKR_WASM_BASE64__|__MKR_EXPORT_SAVE_ID__|__MKR_EXPORT_TITLE__/g,
        function (placeholder) {
            if (placeholder === "__MKR_WASM_BASE64__") {
                return assets.wasmBase64;
            }
            if (placeholder === "__MKR_EXPORT_SAVE_ID__") {
                return escapedStem;
            }
            if (placeholder === "__MKR_EXPORT_TITLE__") {
                return title;
            }
            return scripts;
        }
    );
}

async function _mkrSaveProject(name, content) {
    var handle = null;
    var picker = _mkrShowSavePicker(name, "Monokrom project", "text/plain", ".mkr");
    if (picker !== null) {
        try {
            handle = await picker;
        } catch (err) {
            if (err && err.name === "AbortError") {
                _mkrCompleteSave(2, "");
                return;
            }
            console.warn("Monokrom save picker failed:", err);
        }
    }
    try {
        if (handle !== null) {
            await _mkrWriteFileHandle(handle, content);
            _mkrCompleteSave(1, handle.name || name);
        } else {
            _mkrTriggerDownload(name, content, "text/plain");
            _mkrCompleteSave(1, name);
        }
    } catch (err) {
        console.error("Monokrom project save failed:", err);
        _mkrCompleteSave(0, "");
    }
}

async function _mkrExportGame(name, html) {
    var handle = null;
    var picker = _mkrShowSavePicker(name, "HTML document", "text/html", ".html");
    if (picker !== null) {
        try {
            handle = await picker;
        } catch (err) {
            if (err && err.name === "AbortError") {
                _mkrCompleteSave(2, "");
                return;
            }
            console.warn("Monokrom export picker failed:", err);
        }
    }
    try {
        var assets = await _mkrLoadRuntimeAssets();
        var filename = handle !== null ? (handle.name || name) : name;
        var finalHtml = _mkrBuildExportHtml(html, assets, filename);
        if (handle !== null) {
            await _mkrWriteFileHandle(handle, finalHtml);
        } else {
            _mkrTriggerDownload(filename, finalHtml, "text/html");
        }
        _mkrCompleteSave(1, filename);
    } catch (err) {
        console.error("Monokrom export failed:", err);
        _mkrCompleteSave(0, "");
    }
}

// Monokrom miniquad plugin - game export and embedded game hooks
miniquad_add_plugin({
    register_plugin: function (importObject) {
        importObject.env.monokrom_save_project = function (
            name_ptr,
            name_len,
            data_ptr,
            data_len
        ) {
            var name_buf = new Uint8Array(wasm_memory.buffer, name_ptr, name_len);
            var name = new TextDecoder().decode(name_buf);
            var data_buf = new Uint8Array(wasm_memory.buffer, data_ptr, data_len);
            var content = new TextDecoder().decode(data_buf);
            _mkrSaveProject(name, content);
        };

        importObject.env.monokrom_export_game = function (
            name_ptr,
            name_len,
            html_ptr,
            html_len
        ) {
            var name_buf = new Uint8Array(wasm_memory.buffer, name_ptr, name_len);
            var name = new TextDecoder().decode(name_buf);
            var html_buf = new Uint8Array(wasm_memory.buffer, html_ptr, html_len);
            var html = new TextDecoder().decode(html_buf);
            _mkrExportGame(name, html);
        };

        importObject.env.monokrom_request_upload = function () {
            var input = document.createElement("input");
            input.type = "file";
            input.accept = ".mkr";
            input.onchange = function (e) {
                var file = e.target.files[0];
                if (!file) return;
                var reader = new FileReader();
                reader.onload = function (ev) {
                    if (
                        typeof wasm_exports !== "undefined" &&
                        wasm_exports &&
                        wasm_exports.monokrom_upload_complete
                    ) {
                        var name = js_object(file.name);
                        var content = js_object(ev.target.result);
                        wasm_exports.monokrom_upload_complete(name, content);
                    }
                };
                reader.onerror = function () {
                    console.error("Monokrom import read failed:", reader.error);
                };
                reader.readAsText(file);
            };
            input.click();
        };

        // Explorer-only hooks. The explorer page overrides these with its own plugin.
        importObject.env.monokrom_explorer_request_directory = function () {};
        importObject.env.monokrom_explorer_set_running = function () {};

        importObject.env.monokrom_get_save_id = function () {
            return js_object(
                typeof MONOKROM_SAVE_ID !== "undefined" ? MONOKROM_SAVE_ID : ""
            );
        };

        importObject.env.monokrom_has_embedded_source = function () {
            return (typeof MONOKROM_GAME_SOURCE !== "undefined") ? 1 : 0;
        };

        importObject.env.monokrom_get_embedded_source = function () {
            return js_object(typeof MONOKROM_GAME_SOURCE !== "undefined" ? MONOKROM_GAME_SOURCE : "");
        };
    },
});
