// Monokrom Explorer web integration: directory upload, pointer input, and
// the mobile on-screen gamepad.
(function () {
    var LOGICAL_WIDTH = 160;
    var LOGICAL_HEIGHT = 144;
    var BROWSE_RIGHT = 32;
    var BROWSE_TOP = 126;

    var isMobile =
        /Android|iPhone|iPad|iPod|Mobile/i.test(navigator.userAgent) ||
        (navigator.maxTouchPoints > 0 &&
            typeof window.matchMedia === "function" &&
            window.matchMedia("(pointer: coarse)").matches);

    var running = false;
    var lastLandscape = window.innerWidth > window.innerHeight;
    var canvas = document.getElementById("glcanvas");
    var gamepad = document.getElementById("explorer-gamepad");
    var activeCanvasPointer = null;
    var heldButtons = [];
    var buttonByPointer = {};

    function scheduleCanvasResize() {
        if (!canvas || typeof resize !== "function") return;
        setTimeout(function () {
            if (typeof wasm_exports !== "undefined" && wasm_exports &&
                typeof wasm_exports.resize === "function") {
                resize(canvas, wasm_exports.resize);
            }
        }, 0);
    }

    function updateGamepadVisibility() {
        if (!document.body) return;
        document.body.classList.toggle("mobile-running", running && isMobile);
        scheduleCanvasResize();
    }

    function sendVirtualKeyDown(code) {
        if (typeof wasm_exports === "undefined" || !wasm_exports) return;
        wasm_exports.key_down(code, 0, false);
    }

    function sendVirtualKeyUp(code) {
        if (typeof wasm_exports === "undefined" || !wasm_exports) return;
        wasm_exports.key_up(code, 0);
    }

    function releaseButton(pointerId) {
        var entry = buttonByPointer[pointerId];
        if (!entry) return;
        delete buttonByPointer[pointerId];
        var remaining = 0;
        Object.keys(buttonByPointer).forEach(function (id) {
            if (buttonByPointer[id] === entry) remaining += 1;
        });
        var heldIndex = heldButtons.indexOf(entry);
        if (remaining === 0 && heldIndex !== -1) {
            heldButtons.splice(heldIndex, 1);
            entry.classList.remove("active");
            sendVirtualKeyUp(entry._mkrSappCode);
        }
    }

    function releaseAllButtons(deferKeyUp) {
        if (heldButtons.length === 0) return;
        var active = heldButtons.slice();
        buttonByPointer = {};
        heldButtons = [];
        active.forEach(function (entry) {
            entry.classList.remove("active");
        });
        if (gamepad) {
            Array.prototype.forEach.call(
                gamepad.querySelectorAll(".pad-btn.active"),
                function (btn) { btn.classList.remove("active"); }
            );
        }
        if (deferKeyUp) {
            setTimeout(function () {
                active.forEach(function (entry) {
                    sendVirtualKeyUp(entry._mkrSappCode);
                });
            }, 0);
        } else {
            active.forEach(function (entry) {
                sendVirtualKeyUp(entry._mkrSappCode);
            });
        }
    }

    function setupGamepadButtons() {
        if (!gamepad) return;
        Array.prototype.forEach.call(gamepad.querySelectorAll(".pad-btn"), function (btn) {
            var key = btn.getAttribute("data-key");
            if (!key) return;
            var code = into_sapp_keycode(key);
            btn._mkrSappCode = code;

            btn.addEventListener("pointerdown", function (event) {
                event.preventDefault();
                event.stopPropagation();
                if (!running) return;
                if (buttonByPointer[event.pointerId]) return;
                try {
                    btn.setPointerCapture(event.pointerId);
                } catch (err) {}
                buttonByPointer[event.pointerId] = btn;
                if (heldButtons.indexOf(btn) === -1) {
                    heldButtons.push(btn);
                    btn.classList.add("active");
                    sendVirtualKeyDown(code);
                }
            });
            ["pointerup", "pointercancel", "lostpointercapture"].forEach(function (type) {
                btn.addEventListener(type, function (event) {
                    event.preventDefault();
                    event.stopPropagation();
                    releaseButton(event.pointerId);
                });
            });
        });
    }

    function onOrientationChanged() {
        var landscape = window.innerWidth > window.innerHeight;
        if (landscape === lastLandscape) return;
        lastLandscape = landscape;
        releaseAllButtons();
        if (activeCanvasPointer !== null && typeof wasm_exports !== "undefined" && wasm_exports) {
            wasm_exports.monokrom_explorer_pointer_event(3, activeCanvasPointer, 0, 0);
            activeCanvasPointer = null;
        }
    }

    function canvasLogicalPoint(clientX, clientY) {
        var rect = canvas.getBoundingClientRect();
        if (rect.width <= 0 || rect.height <= 0) return null;
        var bufferX = (clientX - rect.left) * (canvas.width / rect.width);
        var bufferY = (clientY - rect.top) * (canvas.height / rect.height);
        var scale = Math.max(
            1,
            Math.floor(Math.min(canvas.width / LOGICAL_WIDTH, canvas.height / LOGICAL_HEIGHT))
        );
        var originX = (canvas.width - LOGICAL_WIDTH * scale) / 2;
        var originY = (canvas.height - LOGICAL_HEIGHT * scale) / 2;
        return {
            x: Math.floor((bufferX - originX) / scale),
            y: Math.floor((bufferY - originY) / scale)
        };
    }

    function insideScreen(point) {
        return point &&
            point.x >= 0 && point.x < LOGICAL_WIDTH &&
            point.y >= 0 && point.y < LOGICAL_HEIGHT;
    }

    function insideBrowseButton(point) {
        return point &&
            point.x >= 0 && point.x < BROWSE_RIGHT &&
            point.y >= BROWSE_TOP && point.y < LOGICAL_HEIGHT;
    }

    function canInterceptBrowse() {
        return typeof wasm_exports !== "undefined" &&
            wasm_exports &&
            typeof wasm_exports.monokrom_explorer_browse_intercept === "function" &&
            wasm_exports.monokrom_explorer_browse_intercept() !== 0;
    }

    function sendCanvasPointer(kind, pointerId, point) {
        if (typeof wasm_exports === "undefined" || !wasm_exports) return;
        var mapped = point || { x: 0, y: 0 };
        wasm_exports.monokrom_explorer_pointer_event(kind, pointerId, mapped.x, mapped.y);
    }

    function setupCanvasPointer() {
        if (!canvas) return;

        canvas.addEventListener("pointerdown", function (event) {
            if (running) return;
            if (!event.isPrimary) return;
            if (event.pointerType === "mouse" && event.button !== 0) return;
            var point = canvasLogicalPoint(event.clientX, event.clientY);
            if (!insideScreen(point)) return;
            event.preventDefault();

            if (insideBrowseButton(point) && canInterceptBrowse()) {
                _mkrExplorerBrowseDirectory();
                return;
            }

            activeCanvasPointer = event.pointerId;
            try {
                canvas.setPointerCapture(event.pointerId);
            } catch (err) {}
            sendCanvasPointer(0, event.pointerId, point);
        });

        canvas.addEventListener("pointermove", function (event) {
            if (activeCanvasPointer !== event.pointerId) return;
            var point = canvasLogicalPoint(event.clientX, event.clientY);
            if (!point) return;
            event.preventDefault();
            sendCanvasPointer(1, event.pointerId, point);
        });

        function finishPointer(event, kind) {
            if (activeCanvasPointer !== event.pointerId) return;
            var point = canvasLogicalPoint(event.clientX, event.clientY);
            activeCanvasPointer = null;
            try {
                canvas.releasePointerCapture(event.pointerId);
            } catch (err) {}
            event.preventDefault();
            sendCanvasPointer(kind, event.pointerId, point || { x: 0, y: 0 });
        }

        canvas.addEventListener("pointerup", function (event) {
            finishPointer(event, 2);
        });
        canvas.addEventListener("pointercancel", function (event) {
            finishPointer(event, 3);
        });
        canvas.addEventListener("lostpointercapture", function (event) {
            if (activeCanvasPointer === event.pointerId) {
                activeCanvasPointer = null;
                sendCanvasPointer(3, event.pointerId, { x: 0, y: 0 });
            }
        });
    }

    function readFileText(file) {
        if (typeof file.text === "function") return file.text();
        return new Promise(function (resolve, reject) {
            var reader = new FileReader();
            reader.onload = function (event) { resolve(event.target.result || ""); };
            reader.onerror = function () { reject(reader.error); };
            reader.readAsText(file);
        });
    }

    async function uploadSelectedFiles(wasm, files, directoryMode) {
        if (!wasm || wasm !== wasm_exports) return;
        if (!files.length) return;

        var selected = [];
        var label = directoryMode ? "folder" : "browser files";
        if (directoryMode && files[0].webkitRelativePath) {
            label = files[0].webkitRelativePath.split("/")[0] || label;
        }
        for (var i = 0; i < files.length; i++) {
            var file = files[i];
            if (directoryMode) {
                var relative = file.webkitRelativePath || "";
                if (relative && relative.split("/").length !== 2) continue;
            }
            if (!/\.mkr$/.test(file.name)) continue;
            selected.push({ name: file.name, file: file });
        }

        var contents;
        try {
            contents = await Promise.all(selected.map(function (item) {
                return readFileText(item.file);
            }));
        } catch (err) {
            console.error("Monokrom Explorer directory read failed:", err);
            if (typeof wasm_exports !== "undefined" && wasm_exports === wasm) {
                wasm.monokrom_explorer_upload_end(0);
            }
            return;
        }

        if (typeof wasm_exports === "undefined" || wasm_exports !== wasm) return;

        wasm.monokrom_explorer_upload_begin(js_object(label));
        for (var j = 0; j < selected.length; j++) {
            wasm.monokrom_explorer_upload_file(
                js_object(selected[j].name),
                js_object(contents[j])
            );
        }
        wasm.monokrom_explorer_upload_end(1);
    }

    function _mkrExplorerBrowseDirectory() {
        if (typeof wasm_exports === "undefined" || !wasm_exports) return;
        var wasm = wasm_exports;
        var input = document.createElement("input");
        input.type = "file";
        input.multiple = true;
        var directoryMode = "webkitdirectory" in input;
        if (directoryMode) {
            input.webkitdirectory = true;
        } else {
            input.accept = ".mkr";
        }
        input.style.cssText =
            "position:fixed;left:-10000px;top:0;width:1px;height:1px;opacity:0;";
        document.body.appendChild(input);

        input.addEventListener("change", function () {
            var files = Array.prototype.slice.call(input.files || []);
            if (input.parentNode) input.parentNode.removeChild(input);
            uploadSelectedFiles(wasm, files, directoryMode);
        });
        input.addEventListener("cancel", function () {
            if (input.parentNode) input.parentNode.removeChild(input);
        });
        input.click();
    }

    window._mkrExplorerBrowseDirectory = _mkrExplorerBrowseDirectory;

    miniquad_add_plugin({
        register_plugin: function (importObject) {
            importObject.env.monokrom_explorer_request_directory = function () {
                _mkrExplorerBrowseDirectory();
            };
            importObject.env.monokrom_explorer_set_running = function (isRunning) {
                running = !!isRunning;
                if (!running) releaseAllButtons(true);
                updateGamepadVisibility();
            };
        }
    });

    setupCanvasPointer();
    setupGamepadButtons();
    updateGamepadVisibility();

    if (isMobile) {
        document.addEventListener("contextmenu", function (event) {
            event.preventDefault();
        }, { passive: false });
    }

    window.addEventListener("blur", function () { releaseAllButtons(false); });
    window.addEventListener("resize", onOrientationChanged);
    if (window.screen && window.screen.orientation &&
        typeof window.screen.orientation.addEventListener === "function") {
        window.screen.orientation.addEventListener("change", onOrientationChanged);
    }
    document.addEventListener("visibilitychange", function () {
        if (document.hidden) {
            releaseAllButtons(false);
            if (activeCanvasPointer !== null && typeof wasm_exports !== "undefined" && wasm_exports) {
                sendCanvasPointer(3, activeCanvasPointer, { x: 0, y: 0 });
                activeCanvasPointer = null;
            }
        }
    });
})();
