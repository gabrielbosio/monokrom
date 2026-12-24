var ctx = null;
var memory;

var mkrFallbackStorage = Object.create(null);
var mkrStoragePersistent = false;

(function () {
    try {
        var key = "__mkr_storage_test__";
        localStorage.setItem(key, "1");
        localStorage.removeItem(key);
        mkrStoragePersistent = true;
    } catch (e) {
        mkrStoragePersistent = false;
    }
})();

function mkr_storage_entries() {
    return Object.keys(mkrFallbackStorage);
}

function mkr_storage_length() {
    if (mkrStoragePersistent) {
        try {
            return localStorage.length;
        } catch (e) {
            mkrStoragePersistent = false;
        }
    }
    return mkr_storage_entries().length;
}

function mkr_storage_key(i) {
    if (mkrStoragePersistent) {
        try {
            return localStorage.key(i);
        } catch (e) {
            mkrStoragePersistent = false;
        }
    }
    var keys = mkr_storage_entries();
    return i < keys.length ? keys[i] : null;
}

function mkr_storage_get(key) {
    if (mkrStoragePersistent) {
        try {
            return localStorage.getItem(key);
        } catch (e) {
            mkrStoragePersistent = false;
        }
    }
    return Object.prototype.hasOwnProperty.call(mkrFallbackStorage, key)
        ? mkrFallbackStorage[key]
        : null;
}

function mkr_storage_set(key, value) {
    if (mkrStoragePersistent) {
        try {
            localStorage.setItem(key, value);
            return;
        } catch (e) {
            mkrStoragePersistent = false;
        }
    }
    mkrFallbackStorage[key] = value;
}

function mkr_storage_remove(key) {
    if (mkrStoragePersistent) {
        try {
            localStorage.removeItem(key);
            return;
        } catch (e) {
            mkrStoragePersistent = false;
        }
    }
    delete mkrFallbackStorage[key];
}

function mkr_storage_clear() {
    if (mkrStoragePersistent) {
        try {
            localStorage.clear();
            return;
        } catch (e) {
            mkrStoragePersistent = false;
        }
    }
    mkrFallbackStorage = Object.create(null);
}

params_set_mem = function (wasm_memory, _wasm_exports) {
    memory = wasm_memory;
    ctx = {};
}

params_register_js_plugin = function (importObject) {
    importObject.env.monokrom_storage_persistent = function () {
        return mkrStoragePersistent ? 1 : 0;
    }
    importObject.env.quad_storage_length = function () {
        return mkr_storage_length();
    }
    importObject.env.quad_storage_has_key = function (i) {
        return +(mkr_storage_key(i) != null);
    }
    importObject.env.quad_storage_key = function (i) {
        var key = mkr_storage_key(i);
        return js_object(key == null ? "" : key);
    }
    importObject.env.quad_storage_has_value = function (key) {
        return +(mkr_storage_get(get_js_object(key)) != null);
    }
    importObject.env.quad_storage_get = function (key) {
        var value = mkr_storage_get(get_js_object(key));
        return js_object(value == null ? "" : value);
    }
    importObject.env.quad_storage_set = function (key, value) {
        mkr_storage_set(get_js_object(key), get_js_object(value));
    }
    importObject.env.quad_storage_remove = function (key) {
        mkr_storage_remove(get_js_object(key));
    }
    importObject.env.quad_storage_clear = function () {
        mkr_storage_clear();
    }
}

// quad-storage-sys encodes its version as (major << 24) + (minor << 16) + patch.
// 0.1.0 -> 65536. Must match `quad_storage_crate_version` in quad-storage-sys.
miniquad_add_plugin({
    register_plugin: params_register_js_plugin,
    on_init: params_set_mem,
    name: "quad_storage",
    version: (0 << 24) + (1 << 16) + 0
});
