package com.viewer3d.app;

import android.app.NativeActivity;
import android.content.Intent;
import android.database.Cursor;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Environment;
import android.provider.MediaStore;
import android.provider.OpenableColumns;
import android.provider.Settings;
import android.view.WindowManager;

import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;

public class MainActivity extends NativeActivity {
    private static final int REQ_STORAGE = 101;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        requestStorageAccess();
        handleIntent(getIntent());
    }

    @Override
    protected void onResume() {
        super.onResume();
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        handleIntent(getIntent());
    }

    @Override
    public void onWindowFocusChanged(boolean hasFocus) {
        super.onWindowFocusChanged(hasFocus);
        if (hasFocus) {
            getWindow().getDecorView().invalidate();
        }
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
        handleIntent(intent);
    }

    private void requestStorageAccess() {
        try {
            if (Build.VERSION.SDK_INT >= 30) {
                if (!Environment.isExternalStorageManager()) {
                    try {
                        Intent i = new Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION,
                                Uri.parse("package:" + getPackageName()));
                        startActivity(i);
                    } catch (Exception e) {
                        try {
                            startActivity(new Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION));
                        } catch (Exception ignored) { }
                    }
                }
            } else {
                requestPermissions(new String[]{
                        android.Manifest.permission.READ_EXTERNAL_STORAGE,
                        android.Manifest.permission.WRITE_EXTERNAL_STORAGE
                }, REQ_STORAGE);
            }
        } catch (Exception ignored) { }
    }

    private void handleIntent(Intent intent) {
        if (intent == null) return;
        try {
            Uri uri = intent.getData();
            if (uri == null) return;
            String name = "shared_file.bin";
            try {
                if ("content".equals(uri.getScheme())) {
                    Cursor c = getContentResolver().query(uri, null, null, null, null);
                    if (c != null) {
                        try {
                            int idx = c.getColumnIndex(OpenableColumns.DISPLAY_NAME);
                            if (idx >= 0 && c.moveToFirst()) {
                                String dn = c.getString(idx);
                                if (dn != null && !dn.isEmpty()) name = dn;
                            }
                        } finally {
                            c.close();
                        }
                    }
                } else {
                    String last = uri.getLastPathSegment();
                    if (last != null && !last.isEmpty()) name = last;
                }
            } catch (Exception ignored) { }

            File tmp;
            if ("file".equals(uri.getScheme()) && uri.getPath() != null) {
                tmp = new File(uri.getPath());
            } else {
                if (!name.contains(".")) name = name + ".bin";
                tmp = new File(getCacheDir(), name);
                InputStream in = getContentResolver().openInputStream(uri);
                if (in == null) return;
                try {
                    FileOutputStream out = new FileOutputStream(tmp);
                    try {
                        byte[] buf = new byte[65536];
                        int n;
                        while ((n = in.read(buf)) > 0) out.write(buf, 0, n);
                    } finally {
                        out.close();
                    }
                } finally {
                    in.close();
                }
            }
            System.setProperty("OPEN_FILE_PATH", tmp.getAbsolutePath());
        } catch (Exception ignored) { }
    }
}
