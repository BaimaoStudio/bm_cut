package com.bmcut.shelf.overlaytest;

import android.content.Context;
import android.content.res.ColorStateList;
import android.graphics.Color;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.RippleDrawable;
import android.view.Gravity;
import android.view.View;
import android.widget.Button;
import android.widget.LinearLayout;
import android.widget.TextView;

final class Ui {
    static final int INK = Color.rgb(36, 52, 71);
    static final int MUTED = Color.rgb(95, 111, 130);
    static final int ACCENT = Color.rgb(52, 94, 130);
    static final int PAPER = Color.rgb(249, 251, 254);
    static final int BACKGROUND = Color.rgb(239, 243, 248);

    static int dp(Context c, float value) {
        return Math.round(value * c.getResources().getDisplayMetrics().density);
    }

    static GradientDrawable surface(Context c, int color, int radius) {
        GradientDrawable drawable = new GradientDrawable();
        drawable.setColor(color);
        drawable.setCornerRadius(dp(c, radius));
        return drawable;
    }

    static LinearLayout column(Context c) {
        LinearLayout layout = new LinearLayout(c);
        layout.setOrientation(LinearLayout.VERTICAL);
        return layout;
    }

    static TextView text(Context c, String value, int size, int color, boolean bold) {
        TextView view = new TextView(c);
        view.setText(value);
        view.setTextSize(size);
        view.setTextColor(color);
        view.setFontFeatureSettings("tnum");
        view.setIncludeFontPadding(false);
        if (bold) view.setTypeface(Typeface.create("sans-serif-medium", Typeface.NORMAL));
        view.setLineSpacing(dp(c, 3), 1);
        return view;
    }

    static Button button(Context c, String label, boolean primary, Runnable action) {
        Button button = new Button(c);
        button.setText(label);
        button.setTextSize(15);
        button.setAllCaps(false);
        button.setGravity(Gravity.CENTER);
        button.setMinHeight(dp(c, 48));
        button.setMinimumHeight(dp(c, 48));
        button.setMinWidth(0);
        button.setMinimumWidth(0);
        button.setPadding(dp(c, 16), dp(c, 10), dp(c, 16), dp(c, 10));
        button.setTextColor(primary ? Color.WHITE : INK);
        button.setBackground(new RippleDrawable(
            ColorStateList.valueOf(0x20345E82),
            surface(c, primary ? ACCENT : 0xFFE7EDF5, 14), null));
        button.setElevation(0);
        button.setStateListAnimator(null);
        button.setOnClickListener(v -> action.run());
        return button;
    }

    static void add(LinearLayout parent, View child, int top) {
        LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(-1, -2);
        params.topMargin = dp(parent.getContext(), top);
        parent.addView(child, params);
    }

    private Ui() {}
}
