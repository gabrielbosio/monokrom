package monokrom;

import android.app.Activity;
import android.content.ContentResolver;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.database.Cursor;
import android.net.Uri;
import android.provider.DocumentsContract;
import android.util.Log;

import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.ArrayList;
import java.util.Collections;
import java.util.Comparator;
import java.util.List;

public final class ExplorerBridge {
    private static final String TAG = "MonokromExplorer";
    private static final String PREFS = "monokrom_explorer";
    private static final String KEY_TREE_URI = "tree_uri";
    private static final String KEY_LABEL = "label";
    private static final int REQUEST_DIRECTORY = 4107;
    private static final Object LOAD_LOCK = new Object();

    private static final class GameFile {
        final String name;
        final byte[] content;

        GameFile(String name, byte[] content) {
            this.name = name;
            this.content = content;
        }
    }

    private ExplorerBridge() {}

    private static native void nativeLoadBegin(String label);
    private static native void nativeLoadFile(String name, byte[] content);
    private static native void nativeLoadEnd(int status, String message);

    private static SharedPreferences prefs(Context context) {
        return context.getSharedPreferences(PREFS, Context.MODE_PRIVATE);
    }

    private static Uri savedTreeUri(Context context) {
        String value = prefs(context).getString(KEY_TREE_URI, null);
        if (value == null || value.isEmpty()) return null;
        try {
            return Uri.parse(value);
        } catch (Exception e) {
            return null;
        }
    }

    public static void openDirectoryPicker(final Activity activity) {
        activity.runOnUiThread(new Runnable() {
            @Override
            public void run() {
                try {
                    Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT_TREE);
                    intent.addFlags(
                        Intent.FLAG_GRANT_READ_URI_PERMISSION |
                        Intent.FLAG_GRANT_WRITE_URI_PERMISSION |
                        Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION
                    );
                    activity.startActivityForResult(intent, REQUEST_DIRECTORY);
                } catch (Exception e) {
                    nativeLoadEnd(0, "could not open directory picker: " + message(e));
                }
            }
        });
    }

    public static void onActivityResult(
        Activity activity,
        int requestCode,
        int resultCode,
        Intent data
    ) {
        if (requestCode != REQUEST_DIRECTORY) return;
        if (resultCode != Activity.RESULT_OK || data == null) return;
        final Uri tree = data.getData();
        if (tree == null) return;

        ContentResolver resolver = activity.getContentResolver();
        int both = Intent.FLAG_GRANT_READ_URI_PERMISSION |
            Intent.FLAG_GRANT_WRITE_URI_PERMISSION;
        try {
            resolver.takePersistableUriPermission(tree, both);
        } catch (SecurityException e) {
            try {
                resolver.takePersistableUriPermission(
                    tree,
                    Intent.FLAG_GRANT_READ_URI_PERMISSION
                );
            } catch (SecurityException ignored) {
                Log.w(TAG, "Could not persist directory permission", ignored);
            }
        }

        String label = queryDisplayName(activity, tree);
        prefs(activity).edit()
            .putString(KEY_TREE_URI, tree.toString())
            .putString(KEY_LABEL, label)
            .apply();

        loadDirectoryAsync(activity.getApplicationContext(), tree, label);
    }

    public static void loadSavedDirectory(Activity activity) {
        final Context context = activity.getApplicationContext();
        final Uri tree = savedTreeUri(context);
        if (tree == null) {
            nativeLoadEnd(2, "");
            return;
        }
        String label = prefs(context).getString(KEY_LABEL, "games");
        loadDirectoryAsync(context, tree, label);
    }

    private static void loadDirectoryAsync(
        final Context context,
        final Uri tree,
        final String label
    ) {
        new Thread(new Runnable() {
            @Override
            public void run() {
                loadDirectory(context, tree, label);
            }
        }).start();
    }

    private static void loadDirectory(Context context, Uri tree, String label) {
        synchronized (LOAD_LOCK) {
            try {
                ContentResolver resolver = context.getContentResolver();
                String treeId = DocumentsContract.getTreeDocumentId(tree);
                Uri children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, treeId);
                String[] projection = new String[] {
                    DocumentsContract.Document.COLUMN_DOCUMENT_ID,
                    DocumentsContract.Document.COLUMN_DISPLAY_NAME,
                    DocumentsContract.Document.COLUMN_MIME_TYPE
                };

                List<GameFile> files = new ArrayList<GameFile>();
                try (Cursor cursor = resolver.query(children, projection, null, null, null)) {
                    if (cursor == null) {
                        nativeLoadEnd(0, "directory is unavailable");
                        return;
                    }
                    while (cursor.moveToNext()) {
                        String id = cursor.getString(0);
                        String name = cursor.getString(1);
                        String mime = cursor.getString(2);
                        if (id == null || name == null) continue;
                        if (DocumentsContract.Document.MIME_TYPE_DIR.equals(mime)) continue;
                        if (!name.endsWith(".mkr")) continue;
                        Uri document = DocumentsContract.buildDocumentUriUsingTree(tree, id);
                        try (InputStream input = resolver.openInputStream(document)) {
                            if (input == null) continue;
                            files.add(new GameFile(name, readAll(input)));
                        } catch (Exception e) {
                            Log.w(TAG, "Skipping unreadable document " + name, e);
                        }
                    }
                }

                Collections.sort(files, new Comparator<GameFile>() {
                    @Override
                    public int compare(GameFile a, GameFile b) {
                        return a.name.compareTo(b.name);
                    }
                });

                nativeLoadBegin(label);
                for (GameFile file : files) {
                    nativeLoadFile(file.name, file.content);
                }
                nativeLoadEnd(1, "");
            } catch (Exception e) {
                nativeLoadEnd(0, "cannot read directory: " + message(e));
            }
        }
    }

    private static String queryDisplayName(Context context, Uri uri) {
        String[] projection = new String[] {
            DocumentsContract.Document.COLUMN_DISPLAY_NAME
        };
        try (Cursor cursor = context.getContentResolver().query(
            uri,
            projection,
            null,
            null,
            null
        )) {
            if (cursor != null && cursor.moveToFirst()) {
                String name = cursor.getString(0);
                if (name != null && !name.isEmpty()) return name;
            }
        } catch (Exception ignored) {}
        String last = uri.getLastPathSegment();
        return last != null && !last.isEmpty() ? last : "games";
    }

    private static Uri findChild(Context context, Uri tree, String displayName) {
        ContentResolver resolver = context.getContentResolver();
        String treeId = DocumentsContract.getTreeDocumentId(tree);
        Uri children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, treeId);
        String[] projection = new String[] {
            DocumentsContract.Document.COLUMN_DOCUMENT_ID,
            DocumentsContract.Document.COLUMN_DISPLAY_NAME
        };
        try (Cursor cursor = resolver.query(children, projection, null, null, null)) {
            if (cursor == null) return null;
            while (cursor.moveToNext()) {
                String id = cursor.getString(0);
                String name = cursor.getString(1);
                if (displayName.equals(name) && id != null) {
                    return DocumentsContract.buildDocumentUriUsingTree(tree, id);
                }
            }
        } catch (Exception e) {
            Log.w(TAG, "Could not query directory children", e);
        }
        return null;
    }

    public static byte[] readSave(Activity activity, String name) {
        Uri tree = savedTreeUri(activity);
        if (tree == null) return null;
        try {
            Uri document = findChild(activity, tree, name);
            if (document == null) return null;
            try (InputStream input = activity.getContentResolver().openInputStream(document)) {
                if (input == null) return null;
                return readAll(input);
            }
        } catch (Exception e) {
            Log.w(TAG, "Could not read save " + name, e);
            return null;
        }
    }

    public static String writeSave(Activity activity, String name, byte[] data) {
        Uri tree = savedTreeUri(activity);
        if (tree == null) return "no directory selected";
        try {
            ContentResolver resolver = activity.getContentResolver();
            Uri document = findChild(activity, tree, name);
            if (document == null) {
                String treeId = DocumentsContract.getTreeDocumentId(tree);
                Uri parent = DocumentsContract.buildDocumentUriUsingTree(tree, treeId);
                document = DocumentsContract.createDocument(
                    resolver,
                    parent,
                    "application/octet-stream",
                    name
                );
                if (document == null) return "could not create " + name;
            }
            try (OutputStream output = resolver.openOutputStream(document, "wt")) {
                if (output == null) return "could not open " + name;
                output.write(data);
                output.flush();
            }
            return null;
        } catch (SecurityException e) {
            return "directory is not writable";
        } catch (Exception e) {
            return message(e);
        }
    }

    public static String clearSave(Activity activity, String name) {
        Uri tree = savedTreeUri(activity);
        if (tree == null) return null;
        try {
            Uri document = findChild(activity, tree, name);
            if (document == null) return null;
            if (!DocumentsContract.deleteDocument(activity.getContentResolver(), document)) {
                return "could not delete " + name;
            }
            return null;
        } catch (SecurityException e) {
            return "directory is not writable";
        } catch (Exception e) {
            return message(e);
        }
    }

    private static byte[] readAll(InputStream input) throws IOException {
        ByteArrayOutputStream output = new ByteArrayOutputStream();
        byte[] buffer = new byte[8192];
        int read;
        while ((read = input.read(buffer)) != -1) {
            output.write(buffer, 0, read);
        }
        return output.toByteArray();
    }

    private static String message(Exception error) {
        String text = error.getMessage();
        return text != null && !text.isEmpty() ? text : error.getClass().getSimpleName();
    }
}
