package dev.framebind.accessibilitycheck;

import android.accessibilityservice.AccessibilityService;
import android.accessibilityservice.AccessibilityServiceInfo;
import android.app.UiAutomation;
import android.graphics.Rect;
import android.os.Build;
import android.os.Bundle;
import android.os.SystemClock;
import android.view.InputDevice;
import android.view.KeyCharacterMap;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.accessibility.AccessibilityEvent;
import android.view.accessibility.AccessibilityNodeInfo;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.List;
import java.util.Set;
import java.util.function.BooleanSupplier;
import java.util.function.Predicate;

/**
 * The gallery's screen as a screen reader has it: its nodes, its events, and the actions and input
 * sent to it. Every action and input first checks that the gallery's window is the active one, and
 * every wait ends at a limit. No text read here may go into a message: a message goes to the
 * terminal.
 */
final class Screen {
    /** A check that did not hold. The message holds fixed words and numbers only. */
    static final class Failed extends RuntimeException {
        private static final long serialVersionUID = 1L;

        Failed(String message) {
            super(message);
        }
    }

    /** The gallery's window is not in front, so nothing more is sent. The message says what is. */
    static final class OtherWindow extends RuntimeException {
        private static final long serialVersionUID = 1L;

        OtherWindow(boolean noWindow) {
            super(noWindow ? "no window is" : "a window of another app is");
        }
    }

    /** One reading of the node tree, parents before their children. */
    static final class Tree {
        final List<AccessibilityNodeInfo> nodes = new ArrayList<>();
        /** For each node the index of the node it was reached from, -1 for the root. */
        final List<Integer> parents = new ArrayList<>();
        /** Children a node names that gave no answer. */
        int missing;
        /** Nodes reached a second time. */
        int repeated;
        /** Whether the walk stopped at its limit. */
        boolean cut;

        boolean isUnder(int node, AccessibilityNodeInfo ancestor) {
            for (int at = parents.get(node); at >= 0; at = parents.get(at)) {
                if (nodes.get(at).equals(ancestor)) return true;
            }
            return false;
        }
    }

    static final String GALLERY = "dev.framebind.gallery";
    private static final int MAX_NODES = 2_000;
    private static final int MAX_EVENTS = 20_000;
    private static final int MAX_PAGES = 25;
    private static final long WAIT_MS = 3_000;
    private static final long POLL_MS = 100;
    private static final int NO_WINDOW_POLLS = 10;
    /** Time for a page jump to be drawn and to reach the tree. */
    private static final long PAGE_MS = 300;

    final UiAutomation automation;
    private final long deadline;
    private final List<AccessibilityEvent> events = new ArrayList<>();

    Screen(UiAutomation automation, long limitMs) {
        this.automation = automation;
        deadline = SystemClock.uptimeMillis() + limitMs;
        automation.setOnAccessibilityEventListener(this::keep);
    }

    private void keep(AccessibilityEvent event) {
        if (!GALLERY.contentEquals(orEmpty(event.getPackageName()))) return;
        synchronized (events) {
            if (events.size() < MAX_EVENTS) events.add(event);
        }
    }

    // --- Waiting ---

    /** Whether {@code condition} came true within the wait's limit. */
    boolean within(BooleanSupplier condition) {
        long end = Math.min(SystemClock.uptimeMillis() + WAIT_MS, deadline);
        while (true) {
            if (condition.getAsBoolean()) return true;
            if (SystemClock.uptimeMillis() >= end) return false;
            SystemClock.sleep(POLL_MS);
        }
    }

    void await(String what, BooleanSupplier condition) {
        if (!within(condition)) throw new Failed(what);
    }

    static void require(boolean holds, String what) {
        if (!holds) throw new Failed(what);
    }

    // --- Reading ---

    /** The active window's root, asked of the app and not of the cache; only the gallery's. */
    AccessibilityNodeInfo front() {
        if (SystemClock.uptimeMillis() >= deadline) throw new Failed("out of time");
        clearCache();
        AccessibilityNodeInfo root = automation.getRootInActiveWindow();
        // While a window changes (the keyboard opens) there can be no active one for a moment.
        for (int i = 0; root == null && i < NO_WINDOW_POLLS; i++) {
            SystemClock.sleep(POLL_MS);
            root = automation.getRootInActiveWindow();
        }
        if (root == null || !GALLERY.contentEquals(orEmpty(root.getPackageName()))) {
            throw new OtherWindow(root == null);
        }
        return root;
    }

    private void clearCache() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            automation.clearCache();
        } else {
            // Setting the service info clears the cache on the versions with no call for it.
            AccessibilityServiceInfo info = automation.getServiceInfo();
            if (info != null) automation.setServiceInfo(info);
        }
    }

    Tree read() {
        Tree tree = new Tree();
        Set<AccessibilityNodeInfo> seen = new HashSet<>();
        AccessibilityNodeInfo root = front();
        seen.add(root);
        tree.nodes.add(root);
        tree.parents.add(-1);
        for (int at = 0; at < tree.nodes.size(); at++) {
            AccessibilityNodeInfo node = tree.nodes.get(at);
            for (int i = 0; i < node.getChildCount(); i++) {
                if (tree.nodes.size() >= MAX_NODES) {
                    tree.cut = true;
                    return tree;
                }
                AccessibilityNodeInfo child = node.getChild(i);
                if (child == null) {
                    tree.missing++;
                } else if (!seen.add(child)) {
                    tree.repeated++;
                } else {
                    tree.nodes.add(child);
                    tree.parents.add(at);
                }
            }
        }
        return tree;
    }

    /** The first node named {@code name} that {@code kind} accepts, or null. */
    AccessibilityNodeInfo look(String name, Predicate<AccessibilityNodeInfo> kind) {
        for (AccessibilityNodeInfo node : read().nodes) {
            if (isNamed(node, name) && kind.test(node)) return node;
        }
        return null;
    }

    /** As {@link #look}, paging the screen's scroller down and then up until the node shows. */
    AccessibilityNodeInfo find(String name, Predicate<AccessibilityNodeInfo> kind) {
        for (int way : new int[] {
            AccessibilityNodeInfo.ACTION_SCROLL_FORWARD, AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD
        }) {
            for (int page = 0; page < MAX_PAGES; page++) {
                AccessibilityNodeInfo found = look(name, kind);
                if (found != null) return found;
                AccessibilityNodeInfo scroller = scroller();
                if (scroller == null || !offers(scroller, way) || !act(scroller, way, null)) break;
                SystemClock.sleep(PAGE_MS);
            }
        }
        // The name is one of this app's own list, never read from the screen.
        throw new Failed("no node " + name);
    }

    /** The largest node that pages, or null. */
    AccessibilityNodeInfo scroller() {
        AccessibilityNodeInfo largest = null;
        long area = 0;
        for (AccessibilityNodeInfo node : read().nodes) {
            if (!node.isScrollable() || node.getRangeInfo() != null) continue;
            Rect box = bounds(node);
            long size = (long) box.width() * box.height();
            if (size > area) {
                largest = node;
                area = size;
            }
        }
        return largest;
    }

    /** The node again, as the app has it now. */
    static AccessibilityNodeInfo again(AccessibilityNodeInfo node) {
        require(node.refresh(), "the node is gone");
        return node;
    }

    static Rect bounds(AccessibilityNodeInfo node) {
        Rect box = new Rect();
        node.getBoundsInScreen(box);
        return box;
    }

    static boolean offers(AccessibilityNodeInfo node, int action) {
        for (AccessibilityNodeInfo.AccessibilityAction offered : node.getActionList()) {
            if (offered.getId() == action) return true;
        }
        return false;
    }

    static boolean isClickable(AccessibilityNodeInfo node) {
        return offers(node, AccessibilityNodeInfo.ACTION_CLICK);
    }

    /** A field is named by its hint, any other node by its description ("name" or "name, value"). */
    static boolean isNamed(AccessibilityNodeInfo node, String name) {
        CharSequence said = node.isEditable() ? node.getHintText() : node.getContentDescription();
        String text = orEmpty(said);
        return text.equals(name) || text.startsWith(name + ",");
    }

    static String orEmpty(CharSequence text) {
        return text == null ? "" : text.toString();
    }

    /** Every text {@code node} holds. */
    static List<CharSequence> texts(AccessibilityNodeInfo node) {
        List<CharSequence> texts = new ArrayList<>();
        texts.add(node.getText());
        texts.add(node.getContentDescription());
        texts.add(node.getHintText());
        texts.add(node.getStateDescription());
        texts.add(node.getError());
        texts.add(node.getTooltipText());
        texts.add(node.getPaneTitle());
        Bundle extras = node.getExtras();
        for (String key : extras.keySet()) texts.add(extras.getCharSequence(key));
        return texts;
    }

    /** Every text {@code event} holds. */
    static List<CharSequence> texts(AccessibilityEvent event) {
        List<CharSequence> texts = new ArrayList<>(event.getText());
        texts.add(event.getBeforeText());
        texts.add(event.getContentDescription());
        return texts;
    }

    // --- Acting ---

    boolean act(AccessibilityNodeInfo node, int action, Bundle arguments) {
        front();
        return node.performAction(action, arguments);
    }

    void back() {
        front();
        require(
                automation.performGlobalAction(AccessibilityService.GLOBAL_ACTION_BACK),
                "Back was refused");
    }

    /** Types {@code text} as a hardware keyboard would. */
    void type(String text) {
        KeyCharacterMap keys = KeyCharacterMap.load(KeyCharacterMap.VIRTUAL_KEYBOARD);
        KeyEvent[] strokes = keys.getEvents(text.toCharArray());
        require(strokes != null, "the made-up text has no keys");
        for (KeyEvent stroke : strokes) {
            front();
            KeyEvent now = KeyEvent.changeTimeRepeat(stroke, SystemClock.uptimeMillis(), 0);
            require(automation.injectInputEvent(now, true), "a key was refused");
        }
    }

    /** A finger's hover, as touch exploration sends one. */
    boolean hover(int action, long start, Rect target) {
        front();
        MotionEvent event =
                MotionEvent.obtain(
                        start,
                        SystemClock.uptimeMillis(),
                        action,
                        target.exactCenterX(),
                        target.exactCenterY(),
                        0);
        event.setSource(InputDevice.SOURCE_TOUCHSCREEN);
        boolean sent = automation.injectInputEvent(event, true);
        event.recycle();
        return sent;
    }

    // --- Events ---

    /** How many events have come; a mark for {@link #heard}. */
    int mark() {
        synchronized (events) {
            return events.size();
        }
    }

    List<AccessibilityEvent> since(int mark) {
        synchronized (events) {
            return new ArrayList<>(events.subList(mark, events.size()));
        }
    }

    /** The first event of {@code type} after {@code mark} that {@code is} accepts, or null. */
    AccessibilityEvent heard(int mark, int type, Predicate<AccessibilityEvent> is) {
        for (AccessibilityEvent event : since(mark)) {
            if (event.getEventType() == type && is.test(event)) return event;
        }
        return null;
    }

    void awaitEvent(String what, int mark, int type, Predicate<AccessibilityEvent> is) {
        await("no " + what + " event", () -> heard(mark, type, is) != null);
    }
}
