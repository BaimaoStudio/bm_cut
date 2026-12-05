package com.bmcut.shelf.overlaytest;

import android.Manifest;
import android.app.Activity;
import android.content.ActivityNotFoundException;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.graphics.Insets;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.provider.Settings;
import android.view.Gravity;
import android.view.WindowInsets;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;
import android.widget.Toast;

public final class MainActivity extends Activity {
    private final Handler handler = new Handler(Looper.getMainLooper());
    private TextView state;
    private TextView detail;
    private Button start;
    private Button stop;
    private final Runnable refresh = new Runnable() {
        @Override public void run() {
            updateState();
            handler.postDelayed(this, 600);
        }
    };

    @Override public void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        if (Build.VERSION.SDK_INT >= 30) getWindow().setDecorFitsSystemWindows(false);
        getWindow().getDecorView().setSystemUiVisibility(
            android.view.View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR |
            android.view.View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR);

        ScrollView scroll = new ScrollView(this);
        scroll.setFillViewport(true);
        scroll.setBackgroundColor(Ui.BACKGROUND);
        if (Build.VERSION.SDK_INT >= 30) {
            scroll.setOnApplyWindowInsetsListener((v, insets) -> {
                Insets bars = insets.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout());
                v.setPadding(bars.left, bars.top, bars.right, bars.bottom);
                return insets;
            });
        }
        FrameLayout frame = new FrameLayout(this);
        scroll.addView(frame, new ScrollView.LayoutParams(-1, -1));
        LinearLayout page = Ui.column(this);
        int width = Math.min(getResources().getDisplayMetrics().widthPixels, Ui.dp(this, 608));
        FrameLayout.LayoutParams pageParams = new FrameLayout.LayoutParams(width, -2, Gravity.TOP | Gravity.CENTER_HORIZONTAL);
        page.setPadding(Ui.dp(this, 24), Ui.dp(this, 60), Ui.dp(this, 24), Ui.dp(this, 36));
        frame.addView(page, pageParams);

        Ui.add(page, Ui.text(this, "随手台", 32, Ui.INK, true), 0);
        Ui.add(page, Ui.text(this, "顶部悬浮测试 · 0.1.0", 14, Ui.MUTED, false), 8);
        Ui.add(page, Ui.text(this, "离开这个页面，\n随手台也在手边。", 24, Ui.INK, true), 32);
        Ui.add(page, Ui.text(this, "顶部留一个小横条。点开、收起，再切换到其他应用试试。", 16, Ui.MUTED, false), 14);

        LinearLayout card = Ui.column(this);
        card.setPadding(Ui.dp(this, 22), Ui.dp(this, 22), Ui.dp(this, 22), Ui.dp(this, 22));
        card.setBackground(Ui.surface(this, Ui.PAPER, 22));
        state = Ui.text(this, "", 19, Ui.INK, true);
        detail = Ui.text(this, "", 14, Ui.MUTED, false);
        Ui.add(card, state, 0);
        Ui.add(card, detail, 10);
        start = Ui.button(this, "允许悬浮显示", true, this::onStartClicked);
        stop = Ui.button(this, "停止悬浮", false, () -> {
            OverlayService.stop(this);
            updateState();
        });
        Ui.add(card, start, 22);
        Ui.add(card, stop, 10);
        Ui.add(page, card, 28);

        Ui.add(page, Ui.text(this, "试一试", 17, Ui.INK, true), 28);
        Ui.add(page, Ui.text(this,
            "1  点顶部横条，展开面板。\n2  点“收起”、点面板外，或在面板标题处上滑。\n3  切换应用后再展开，点“点按测试”。", 14, Ui.MUTED, false), 12);
        Ui.add(page, Ui.button(this, "应用设置", false, () -> {
            OverlayService.collapse(this);
            startActivity(new Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:" + getPackageName())));
        }), 22);
        Ui.add(page, Ui.text(this,
            "小米平板若切换应用后横条消失，可在应用设置中检查悬浮窗和后台省电限制。此版仅验证悬浮交互。", 13, Ui.MUTED, false), 12);
        setContentView(scroll);
    }

    private void onStartClicked() {
        if (!Settings.canDrawOverlays(this)) {
            Intent intent = new Intent(Settings.ACTION_MANAGE_OVERLAY_PERMISSION, Uri.parse("package:" + getPackageName()));
            try { startActivity(intent); }
            catch (ActivityNotFoundException e) { startActivity(new Intent(Settings.ACTION_MANAGE_OVERLAY_PERMISSION)); }
        } else if (OverlayService.active) {
            OverlayService.collapse(this);
            startActivity(new Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_HOME));
        } else if (Build.VERSION.SDK_INT >= 33 && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
            && !getPreferences(MODE_PRIVATE).getBoolean("notification_asked", false)) {
            getPreferences(MODE_PRIVATE).edit().putBoolean("notification_asked", true).apply();
            requestPermissions(new String[]{Manifest.permission.POST_NOTIFICATIONS}, 10);
        } else {
            startOverlay();
        }
    }

    private void startOverlay() {
        if (!Settings.canDrawOverlays(this)) { updateState(); return; }
        try {
            startForegroundService(new Intent(this, OverlayService.class).setAction(OverlayService.START));
        } catch (RuntimeException e) {
            Toast.makeText(this, "未能开启悬浮，请返回应用后重试。", Toast.LENGTH_LONG).show();
        }
        handler.postDelayed(this::updateState, 250);
    }

    @Override public void onRequestPermissionsResult(int code, String[] permissions, int[] results) {
        super.onRequestPermissionsResult(code, permissions, results);
        if (code == 10) startOverlay();
    }

    private void updateState() {
        boolean allowed = Settings.canDrawOverlays(this);
        boolean running = allowed && OverlayService.active;
        state.setText(running ? "顶部悬浮条已开启" : allowed ? "可以开启悬浮条" : "先允许显示在其他应用上方");
        String error = getSharedPreferences(OverlayService.PREFS, MODE_PRIVATE).getString("error", "");
        detail.setText(running ? "现在可以回到桌面，或直接切换其他应用。" : !error.isEmpty() ? error
            : allowed ? "开启后，顶部横条会保留在普通应用上方。" : "在接下来的系统页面中允许“随手台悬浮测试”，然后返回这里。 ");
        start.setText(running ? "回到桌面测试" : allowed ? "开启顶部悬浮条" : "允许悬浮显示");
        stop.setEnabled(running);
        stop.setAlpha(running ? 1f : .4f);
    }

    @Override protected void onResume() {
        super.onResume();
        handler.removeCallbacks(refresh);
        handler.post(refresh);
    }

    @Override protected void onPause() {
        handler.removeCallbacks(refresh);
        super.onPause();
    }
}
