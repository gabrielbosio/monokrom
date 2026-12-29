//% IMPORTS

import monokrom.ExplorerBridge;

//% END

//% MAIN_ACTIVITY_BODY

public void ExplorerOpenDirectory() {
    ExplorerBridge.openDirectoryPicker(this);
}

public void ExplorerLoadSavedDirectory() {
    ExplorerBridge.loadSavedDirectory(this);
}

public byte[] ExplorerReadSave(String name) {
    return ExplorerBridge.readSave(this, name);
}

public String ExplorerWriteSave(String name, byte[] data) {
    return ExplorerBridge.writeSave(this, name, data);
}

public String ExplorerClearSave(String name) {
    return ExplorerBridge.clearSave(this, name);
}

//% END

//% MAIN_ACTIVITY_ON_ACTIVITY_RESULT

ExplorerBridge.onActivityResult(this, requestCode, resultCode, data);

//% END
