package com.bmcut.shelf.overlayprobe;

import android.accessibilityservice.AccessibilityServiceInfo;
import android.app.Instrumentation;
import android.app.UiAutomation;
import android.graphics.Rect;
import android.os.Bundle;
import android.util.Xml;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.accessibility.AccessibilityWindowInfo;
import java.io.StringWriter;
import org.xmlpull.v1.XmlSerializer;

/** Emulator-only probe. A separate package avoids restarting the shelf under test.
 * The shell's `uiautomator dump` only reports the focused window; this retrieves
 * all interactive windows, including the intentionally non-focusable overlay. */
public final class WindowProbe extends Instrumentation {
    @Override public void onCreate(Bundle arguments) {
        super.onCreate(arguments);
        start();
    }

    @Override public void onStart() {
        Bundle result = new Bundle();
        try {
            UiAutomation automation = getUiAutomation();
            AccessibilityServiceInfo info = automation.getServiceInfo();
            info.flags |= AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS
                | AccessibilityServiceInfo.FLAG_REPORT_VIEW_IDS
                | AccessibilityServiceInfo.FLAG_INCLUDE_NOT_IMPORTANT_VIEWS;
            automation.setServiceInfo(info);
            try { automation.waitForIdle(100, 1200); } catch (java.util.concurrent.TimeoutException ignored) {}
            StringWriter writer = new StringWriter();
            XmlSerializer xml = Xml.newSerializer();
            xml.setOutput(writer);
            xml.startTag(null, "hierarchy");
            for (AccessibilityWindowInfo window : automation.getWindows()) {
                AccessibilityNodeInfo root = window.getRoot();
                if (root == null) continue;
                xml.startTag(null, "window");
                xml.attribute(null, "title", string(window.getTitle()));
                writeNode(xml, root);
                xml.endTag(null, "window");
            }
            xml.endTag(null, "hierarchy");
            xml.flush();
            result.putString("xml", writer.toString());
            finish(0, result);
        } catch (Exception e) {
            result.putString("error", e.toString());
            finish(1, result);
        }
    }

    private void writeNode(XmlSerializer xml, AccessibilityNodeInfo node) throws java.io.IOException {
        if (!node.isVisibleToUser()) return;
        xml.startTag(null, "node");
        xml.attribute(null, "text", string(node.getText()));
        xml.attribute(null, "resource-id", string(node.getViewIdResourceName()));
        xml.attribute(null, "content-desc", string(node.getContentDescription()));
        xml.attribute(null, "package", string(node.getPackageName()));
        xml.attribute(null, "enabled", String.valueOf(node.isEnabled()));
        xml.attribute(null, "checkable", String.valueOf(node.isCheckable()));
        xml.attribute(null, "checked", String.valueOf(node.isChecked()));
        xml.attribute(null, "clickable", String.valueOf(node.isClickable()));
        Rect bounds = new Rect();
        node.getBoundsInScreen(bounds);
        xml.attribute(null, "bounds", bounds.toShortString());
        for (int i = 0; i < node.getChildCount(); i++) {
            AccessibilityNodeInfo child = node.getChild(i);
            if (child != null) writeNode(xml, child);
        }
        xml.endTag(null, "node");
    }

    private String string(CharSequence value) { return value == null ? "" : value.toString(); }
}
