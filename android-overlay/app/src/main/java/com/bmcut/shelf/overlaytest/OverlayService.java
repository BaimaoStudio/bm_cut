package com.bmcut.shelf.overlaytest;

import android.app.AppOpsManager;
import android.app.KeyguardManager;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.SharedPreferences;
import android.content.pm.ServiceInfo;
import android.content.res.Configuration;
import android.graphics.Color;
import android.graphics.PixelFormat;
import android.os.Build;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import android.provider.Settings;
import android.util.Log;
import android.view.Gravity;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewConfiguration;
import android.view.WindowInsets;
import android.view.WindowManager;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

public final class OverlayService extends Service {
    static final String START = "com.bmcut.shelf.overlaytest.START";
    static final String STOP = "com.bmcut.shelf.overlaytest.STOP";
    static final String COLLAPSE = "com.bmcut.shelf.overlaytest.COLLAPSE";
    static final String PREFS = "overlay";
    static volatile boolean active;
    private static final String CHANNEL = "overlay_running";
    private final Handler handler = new Handler(Looper.getMainLooper());
    private WindowManager windows;
    private Context windowContext;
    private FrameLayout root;
    private SharedPreferences preferences;
    private AppOpsManager appOps;
    private boolean expanded;
    private boolean screenOff;
    private int opens;
    private int taps;
    private TextView counter;

    private final AppOpsManager.OnOpChangedListener permissionChanged = (op, pkg) -> handler.post(() -> {
        if (!Settings.canDrawOverlays(this)) fail("悬浮窗权限已关闭，请重新允许后开启。");
    });

    private final BroadcastReceiver screenReceiver = new BroadcastReceiver() {
        @Override public void onReceive(Context context, Intent intent) {
            if (Intent.ACTION_SCREEN_OFF.equals(intent.getAction())) {
                screenOff = true;
                expanded = false;
                detach();
            } else if (Intent.ACTION_USER_PRESENT.equals(intent.getAction()) || !getSystemService(KeyguardManager.class).isKeyguardLocked()) {
                screenOff = false;
                show(false, false);
            }
        }
    };

    static void stop(Context context) {
        context.getSharedPreferences(PREFS, MODE_PRIVATE).edit().putBoolean("enabled", false).apply();
        context.stopService(new Intent(context, OverlayService.class));
    }

    static void collapse(Context context) {
        if (active) context.startService(new Intent(context, OverlayService.class).setAction(COLLAPSE));
    }

    @Override public void onCreate() {
        super.onCreate();
        preferences = getSharedPreferences(PREFS, MODE_PRIVATE);
        if (Build.VERSION.SDK_INT >= 30) {
            android.view.Display display = getSystemService(android.hardware.display.DisplayManager.class).getDisplay(android.view.Display.DEFAULT_DISPLAY);
            windowContext = createDisplayContext(display).createWindowContext(WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY, null);
        } else windowContext = this;
        windows = windowContext.getSystemService(WindowManager.class);
        appOps = getSystemService(AppOpsManager.class);
        appOps.startWatchingMode(AppOpsManager.OPSTR_SYSTEM_ALERT_WINDOW, getPackageName(), permissionChanged);
        IntentFilter filter = new IntentFilter(Intent.ACTION_SCREEN_OFF);
        filter.addAction(Intent.ACTION_SCREEN_ON);
        filter.addAction(Intent.ACTION_USER_PRESENT);
        if (Build.VERSION.SDK_INT >= 33) registerReceiver(screenReceiver, filter, RECEIVER_NOT_EXPORTED);
        else registerReceiver(screenReceiver, filter);
    }

    @Override public int onStartCommand(Intent intent, int flags, int startId) {
        String action = intent == null ? null : intent.getAction();
        if (STOP.equals(action) || (action == null && !preferences.getBoolean("enabled", false))) {
            preferences.edit().putBoolean("enabled", false).apply();
            stopSelf();
            return START_NOT_STICKY;
        }
        if (!Settings.canDrawOverlays(this)) {
            fail("请先允许显示在其他应用上方，再开启悬浮条。");
            return START_NOT_STICKY;
        }
        try {
            Notification notification = notification();
            if (Build.VERSION.SDK_INT >= 34) startForeground(1, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE);
            else startForeground(1, notification);
            preferences.edit().putBoolean("enabled", true).remove("error").apply();
            screenOff = !getSystemService(android.os.PowerManager.class).isInteractive();
            active = true;
            if (!screenOff && !getSystemService(KeyguardManager.class).isKeyguardLocked()) show(false, false);
            if (!active) return START_NOT_STICKY;
        } catch (RuntimeException e) {
            Log.e("ShelfOverlay", "Unable to start overlay", e);
            fail("系统未能显示悬浮条，请检查悬浮窗权限后重新开启。");
            return START_NOT_STICKY;
        }
        return START_STICKY;
    }

    private Notification notification() {
        NotificationManager manager = getSystemService(NotificationManager.class);
        NotificationChannel channel = new NotificationChannel(CHANNEL, "顶部悬浮条", NotificationManager.IMPORTANCE_LOW);
        channel.setDescription("悬浮条运行时显示，可随时停止");
        channel.setShowBadge(false);
        manager.createNotificationChannel(channel);
        PendingIntent open = PendingIntent.getActivity(this, 0, new Intent(this, MainActivity.class), PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
        return new Notification.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle("随手台悬浮条已开启")
            .setContentText("点顶部横条展开；可在这里停止悬浮。")
            .setOngoing(true).setOnlyAlertOnce(true).setShowWhen(false)
            .setCategory(Notification.CATEGORY_SERVICE)
            .setContentIntent(open)
            .addAction(new Notification.Action.Builder(null, "收起", serviceAction(1, COLLAPSE)).build())
            .addAction(new Notification.Action.Builder(null, "停止悬浮", serviceAction(2, STOP)).build())
            .build();
    }

    private PendingIntent serviceAction(int code, String action) {
        return PendingIntent.getService(this, code, new Intent(this, OverlayService.class).setAction(action), PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
    }

    private void show(boolean open, boolean animate) {
        if (screenOff) return;
        if (!Settings.canDrawOverlays(this)) { fail("悬浮窗权限已关闭，请重新允许后开启。"); return; }
        boolean wasExpanded = expanded;
        expanded = open;
        if (open && !wasExpanded) opens++;
        Context c = windowContext;
        if (root == null) {
            root = new FrameLayout(c) {
                @Override public boolean dispatchTouchEvent(MotionEvent event) {
                    if (event.getActionMasked() == MotionEvent.ACTION_OUTSIDE) {
                        if (expanded) handler.post(() -> show(false, false));
                        return true;
                    }
                    return super.dispatchTouchEvent(event);
                }
            };
        }
        root.animate().cancel();
        root.setAlpha(1f);
        root.setTranslationY(0);
        root.removeAllViews();
        root.setContentDescription(open ? "随手台悬浮面板" : "随手台顶部横条");
        View content = open ? panel(c) : handle(c);
        root.addView(content, new FrameLayout.LayoutParams(-1, -1));

        int screenWidth;
        int screenHeight;
        if (Build.VERSION.SDK_INT >= 30) {
            android.view.WindowMetrics metrics = windows.getMaximumWindowMetrics();
            android.graphics.Insets insets = metrics.getWindowInsets().getInsetsIgnoringVisibility(
                WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout());
            screenWidth = metrics.getBounds().width() - insets.left - insets.right;
            screenHeight = metrics.getBounds().height() - insets.top - insets.bottom;
        } else {
            android.graphics.Point size = new android.graphics.Point();
            windows.getDefaultDisplay().getSize(size);
            screenWidth = size.x;
            screenHeight = size.y;
        }
        int width = open ? Math.max(Ui.dp(c, 160), Math.min(Ui.dp(c, 560), screenWidth - Ui.dp(c, 32))) : Ui.dp(c, 132);
        int height = open ? Math.min(Ui.dp(c, 336), screenHeight - Ui.dp(c, 24)) : Ui.dp(c, 48);
        WindowManager.LayoutParams params = new WindowManager.LayoutParams(width, height,
            WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY,
            WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE | WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL |
                WindowManager.LayoutParams.FLAG_WATCH_OUTSIDE_TOUCH,
            PixelFormat.TRANSLUCENT);
        params.gravity = Gravity.TOP | Gravity.CENTER_HORIZONTAL;
        params.y = Ui.dp(c, 8);
        params.setTitle(open ? "ShelfOverlay:panel" : "ShelfOverlay:handle");
        if (Build.VERSION.SDK_INT >= 28) params.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_NEVER;
        if (Build.VERSION.SDK_INT >= 30) {
            params.setFitInsetsTypes(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout());
            params.setFitInsetsIgnoringVisibility(true);
        }
        try {
            if (root.isAttachedToWindow()) windows.updateViewLayout(root, params);
            else windows.addView(root, params);
            if (animate && open) {
                content.setAlpha(0);
                content.setTranslationY(-Ui.dp(c, 12));
                content.animate().alpha(1).translationY(0).setDuration(160).start();
            }
        } catch (RuntimeException e) {
            Log.e("ShelfOverlay", "Unable to attach overlay", e);
            fail("悬浮条被系统关闭，请检查权限后重新开启。");
        }
    }

    private View handle(Context c) {
        FrameLayout hitbox = new SwipeTarget(c, true);
        hitbox.setPadding(Ui.dp(c, 6), Ui.dp(c, 6), Ui.dp(c, 6), Ui.dp(c, 6));
        TextView pill = Ui.text(c, "随手台  ⌄", 13, Color.WHITE, true);
        pill.setGravity(Gravity.CENTER);
        pill.setBackground(Ui.surface(c, Ui.INK, 20));
        hitbox.addView(pill, new FrameLayout.LayoutParams(-1, -1));
        hitbox.setContentDescription("展开随手台");
        return hitbox;
    }

    private View panel(Context c) {
        ScrollView scroll = new ScrollView(c);
        scroll.setFillViewport(true);
        scroll.setBackground(Ui.surface(c, Ui.PAPER, 24));
        scroll.setClipToOutline(true);
        LinearLayout body = Ui.column(c);
        body.setPadding(Ui.dp(c, 22), Ui.dp(c, 18), Ui.dp(c, 22), Ui.dp(c, 18));
        scroll.addView(body, new ScrollView.LayoutParams(-1, -2));
        LinearLayout header = new LinearLayout(c);
        header.setGravity(Gravity.CENTER_VERTICAL);
        LinearLayout titles = Ui.column(c);
        Ui.add(titles, Ui.text(c, "随手台", 22, Ui.INK, true), 0);
        Ui.add(titles, Ui.text(c, "顶部悬浮测试", 12, Ui.MUTED, false), 4);
        SwipeTarget titleTouch = new SwipeTarget(c, false);
        titleTouch.addView(titles, new FrameLayout.LayoutParams(-1, -2));
        titleTouch.setContentDescription("向上滑动或点按标题收起");
        header.addView(titleTouch, new LinearLayout.LayoutParams(0, -2, 1));
        header.addView(Ui.button(c, "收起", false, () -> show(false, false)), new LinearLayout.LayoutParams(-2, -2));
        Ui.add(body, header, 0);
        Ui.add(body, Ui.text(c, "切换应用后，也能随手打开。", 17, Ui.INK, true), 22);
        Ui.add(body, Ui.text(c, "点下方按钮确认面板仍可操作。点面板外即可收起。", 14, Ui.MUTED, false), 9);
        counter = Ui.text(c, counterText(), 13, Ui.ACCENT, false);
        Ui.add(body, counter, 16);
        Ui.add(body, Ui.button(c, "点按测试", true, () -> {
            taps++;
            counter.setText(counterText());
        }), 12);
        Ui.add(body, Ui.button(c, "停止悬浮", false, () -> stop(this)), 10);
        return scroll;
    }

    private String counterText() { return "本次运行：展开 " + opens + " 次 · 点按 " + taps + " 次"; }

    private final class SwipeTarget extends FrameLayout {
        private final boolean opening;
        private float startX, startY;
        SwipeTarget(Context context, boolean opening) {
            super(context);
            this.opening = opening;
            setClickable(true);
            setFocusable(true);
        }
        @Override public boolean performClick() {
            super.performClick();
            show(opening, opening);
            return true;
        }
        @Override public boolean onTouchEvent(MotionEvent event) {
            if (event.getActionMasked() == MotionEvent.ACTION_DOWN) {
                startX = event.getRawX(); startY = event.getRawY();
                getParent().requestDisallowInterceptTouchEvent(true);
                return true;
            }
            if (event.getActionMasked() == MotionEvent.ACTION_UP) {
                float dx = event.getRawX() - startX, dy = event.getRawY() - startY;
                int slop = ViewConfiguration.get(getContext()).getScaledTouchSlop();
                if (Math.abs(dy) > Math.max(slop, Ui.dp(getContext(), 24)) && Math.abs(dy) > Math.abs(dx)) {
                    if ((opening && dy > 0) || (!opening && dy < 0)) show(opening, opening);
                } else if (Math.abs(dx) <= slop && Math.abs(dy) <= slop) performClick();
                return true;
            }
            return true;
        }
    }

    @Override public void onConfigurationChanged(Configuration config) {
        super.onConfigurationChanged(config);
        if (active && !screenOff) handler.post(() -> show(expanded, false));
    }

    private void fail(String message) {
        preferences.edit().putBoolean("enabled", false).putString("error", message).apply();
        active = false;
        detach();
        stopSelf();
    }

    private void detach() {
        if (root != null && root.isAttachedToWindow()) windows.removeViewImmediate(root);
        root = null;
    }

    @Override public void onDestroy() {
        active = false;
        handler.removeCallbacksAndMessages(null);
        detach();
        unregisterReceiver(screenReceiver);
        appOps.stopWatchingMode(permissionChanged);
        stopForeground(STOP_FOREGROUND_REMOVE);
        super.onDestroy();
    }

    @Override public IBinder onBind(Intent intent) { return null; }
}
