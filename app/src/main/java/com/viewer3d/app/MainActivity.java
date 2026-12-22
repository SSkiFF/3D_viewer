package com.viewer3d.app;

import android.app.Activity;
import android.app.NativeActivity;
import android.content.Intent;
import android.database.Cursor;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Environment;
import android.os.ParcelFileDescriptor;
import android.provider.MediaStore;
import android.provider.OpenableColumns;
import android.provider.Settings;
import android.view.WindowManager;

import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;

public class MainActivity extends NativeActivity {
    private static final int REQ_STORAGE = 101;
    private static final int REQ_OPEN_DOCUMENT = 202;

    private void enforceKeepScreenOn() {
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                try {
                    getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
                    if (getWindow().getDecorView() != null) {
                        getWindow().getDecorView().setKeepScreenOn(true);
                    }
                } catch (Throwable ignored) { }
            }
        });
    }

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        enforceKeepScreenOn();
        try {
            requestStorageAccess();
        } catch (Throwable t) { t.printStackTrace(); }
        try {
            handleIntent(getIntent());
        } catch (Throwable t) { t.printStackTrace(); }
    }

    public void openSystemDocumentPicker() {
        try {
            Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT);
            intent.addCategory(Intent.CATEGORY_OPENABLE);
            intent.setType("*/*");
            startActivityForResult(intent, REQ_OPEN_DOCUMENT);
        } catch (Throwable t) {
            t.printStackTrace();
            try {
                Intent fallback = new Intent(Intent.ACTION_GET_CONTENT);
                fallback.addCategory(Intent.CATEGORY_OPENABLE);
                fallback.setType("*/*");
                startActivityForResult(fallback, REQ_OPEN_DOCUMENT);
            } catch (Throwable t2) { t2.printStackTrace(); }
        }
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        try {
            super.onActivityResult(requestCode, resultCode, data);
            if (requestCode == REQ_OPEN_DOCUMENT && resultCode == Activity.RESULT_OK && data != null) {
                Uri uri = data.getData();
                if (uri != null) {
                    String name = resolveName(uri, data);
                    if (isPointCloudName(name)) openUriByFd(uri, name);
                    else copyUriToCache(uri, name);
                }
            }
        } catch (Throwable t) {
            t.printStackTrace();
        }
    }

    @Override
    protected void onResume() {
        super.onResume();
        enforceKeepScreenOn();
        try {
            System.setProperty("RESCAN_FILES", "1");
        } catch (Throwable ignored) { }
        try {
            handleIntent(getIntent());
        } catch (Throwable t) { t.printStackTrace(); }
    }

    @Override
    public void onWindowFocusChanged(boolean hasFocus) {
        super.onWindowFocusChanged(hasFocus);
        if (hasFocus) {
            enforceKeepScreenOn();
            try {
                if (getWindow().getDecorView() != null) {
                    getWindow().getDecorView().invalidate();
                }
            } catch (Throwable ignored) { }
        }
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
        handleIntent(intent);
    }

    public void requestAllFileAccess() {
        try {
            requestStorageAccess();
        } catch (Throwable t) {
            t.printStackTrace();
        }
    }

    /** Реальный статус доступа ко всем файлам (Android 11+: MANAGE_EXTERNAL_STORAGE). */
    public boolean isAllFilesAccessGranted() {
        try {
            if (Build.VERSION.SDK_INT >= 30) {
                return Environment.isExternalStorageManager();
            }
            return true;
        } catch (Throwable t) {
            return false;
        }
    }

    /** Открывает системные настройки «Доступ ко всем файлам» для текущего пакета. */
    public void openAllFilesSettings() {
        try {
            if (Build.VERSION.SDK_INT >= 30) {
                try {
                    startActivity(new Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION));
                } catch (Exception e) {
                    try {
                        startActivity(new Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION,
                                Uri.parse("package:" + getPackageName())));
                    } catch (Exception ignored) { }
                }
            } else {
                // Android 10 и ниже: только runtime-разрешения (никаких MANAGE_EXTERNAL_STORAGE).
                requestStoragePermissions();
            }
        } catch (Throwable t) {
            t.printStackTrace();
        }
    }

    /** Запрашивает системный диалог разрешений на память (Android 10 и ниже). */
    public void requestStoragePermissions() {
        try {
            requestPermissions(new String[]{
                    android.Manifest.permission.READ_EXTERNAL_STORAGE,
                    android.Manifest.permission.WRITE_EXTERNAL_STORAGE
            }, REQ_STORAGE);
        } catch (Throwable t) { t.printStackTrace(); }
    }

    private void requestStorageAccess() {
        try {
            if (Build.VERSION.SDK_INT >= 30) {
                // 1. Runtime-разрешения (Android 11+): READ_MEDIA_* и legacy-набор.
                try {
                    requestPermissions(new String[]{
                            android.Manifest.permission.READ_EXTERNAL_STORAGE,
                            android.Manifest.permission.WRITE_EXTERNAL_STORAGE,
                            "android.permission.READ_MEDIA_IMAGES",
                            "android.permission.READ_MEDIA_VIDEO",
                            "android.permission.READ_MEDIA_AUDIO",
                            "android.permission.READ_MEDIA_VISUAL_USER_SELECTED",
                            "android.permission.ACCESS_MEDIA_LOCATION"
                    }, REQ_STORAGE);
                } catch (Throwable t) { t.printStackTrace(); }

                // 2. Полный доступ к файлам (Android 11+): открываем системные настройки.
                if (!Environment.isExternalStorageManager()) {
                    openAllFilesSettings();
                }
            } else {
                // Android 10 (API 29): MANAGE_EXTERNAL_STORAGE не существует —
                // просим READ/WRITE_EXTERNAL_STORAGE (работает вместе с requestLegacyExternalStorage).
                requestStoragePermissions();
            }
        } catch (Exception ignored) { }
    }

    private void handleIntent(Intent intent) {
        if (intent == null) return;
        try {
            Uri uri = intent.getData();
            if (uri == null && intent.getClipData() != null && intent.getClipData().getItemCount() > 0) {
                uri = intent.getClipData().getItemAt(0).getUri();
            }
            if (uri == null) return;
            if ("file".equals(uri.getScheme()) && uri.getPath() != null) {
                File f = new File(uri.getPath());
                if (f.isFile()) {
                    System.setProperty("OPEN_FILE_PATH", f.getAbsolutePath());
                    return;
                }
            }
            String name = resolveName(uri, intent);
            if (isPointCloudName(name)) openUriByFd(uri, name);
            else copyUriToCache(uri, name);
        } catch (Throwable t) {
            t.printStackTrace();
        }
    }

    private String resolveName(Uri uri, Intent intent) {
        String name = null;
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
            }
        } catch (Throwable i) { }
        if (name == null || name.isEmpty()) {
            try {
                String last = uri.getLastPathSegment();
                if (last != null && !last.isEmpty()) name = last;
            } catch (Throwable ignored) { }
        }
        if (name == null || name.isEmpty()) {
            String type = null;
            try { type = intent != null ? intent.getType() : null; } catch (Throwable ignored) { }
            if (type == null) type = "";
            if (type.contains("dwg")) name = "shared_file.dwg";
            else if (type.contains("dxf")) name = "shared_file.dxf";
            else if (type.contains("laz")) name = "shared_file.laz";
            else if (type.contains("las")) name = "shared_file.las";
            else if (type.contains("text") || type.contains("xyz")) name = "shared_file.txt";
            else name = "shared_file.bin";
        }
        name = name.replace('/', '_').replace('\\', '_');
        if (!name.contains(".")) {
            String type = "";
            try { type = intent != null && intent.getType() != null ? intent.getType() : ""; } catch (Throwable ignored) { }
            if (type.contains("dwg")) name += ".dwg";
            else if (type.contains("dxf")) name += ".dxf";
            else if (type.contains("laz")) name += ".laz";
            else if (type.contains("las")) name += ".las";
            else name += ".bin";
        }
        return name;
    }

    private static boolean isPointCloudName(String name) {
        if (name == null) return false;
        String lower = name.toLowerCase();
        return lower.endsWith(".las") || lower.endsWith(".laz");
    }

    /**
     * Открывает дескриптор SAF без копирования файла во внутренний кэш и передаёт
     * его (fd + имя) в Rust через системные свойства для прямого потокового чтения.
     * Для файлов 2.5+ ГБ копирование в кэш невозможно (нет места и это занимает минуты).
     */
    private void openUriByFd(Uri uri, String fallbackName) {
        try {
            String name = resolveName(uri, getIntent());
            if (name == null || name.isEmpty()) name = fallbackName;
            ParcelFileDescriptor pfd = getContentResolver().openFileDescriptor(uri, "r");
            if (pfd == null) {
                copyUriToCache(uri, fallbackName);
                return;
            }
            int fd = pfd.detachFd();
            System.setProperty("OPEN_FILE_FD", String.valueOf(fd));
            System.setProperty("OPEN_FILE_NAME", name);
        } catch (Throwable t) {
            t.printStackTrace();
            copyUriToCache(uri, fallbackName);
        }
    }

    private void copyUriToCache(Uri uri, String fallbackName) {
        try {
            String name = resolveName(uri, getIntent());
            if (name == null || name.isEmpty()) name = fallbackName;
            File tmp = new File(getCacheDir(), name);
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
            System.setProperty("OPEN_FILE_PATH", tmp.getAbsolutePath());
        } catch (Throwable t) {
            t.printStackTrace();
        }
    }
}
