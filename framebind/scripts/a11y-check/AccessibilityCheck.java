package dev.framebind.accessibilitycheck;

import android.accessibilityservice.AccessibilityServiceInfo;
import android.app.Activity;
import android.app.Instrumentation;
import android.app.UiAutomation;
import android.graphics.Rect;
import android.os.Build;
import android.os.Bundle;
import android.os.SystemClock;
import android.view.MotionEvent;
import android.view.accessibility.AccessibilityEvent;
import android.view.accessibility.AccessibilityManager;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.accessibility.AccessibilityNodeInfo.CollectionInfo;
import android.view.accessibility.AccessibilityNodeInfo.CollectionItemInfo;
import android.view.accessibility.AccessibilityNodeInfo.RangeInfo;
import java.util.List;
import java.util.Locale;
import java.util.function.Supplier;

/**
 * Asks the gallery's screen what a screen reader asks and performs a screen reader's actions.
 * scripts/a11y-check.sh starts the gallery on the page a part needs, then runs that part
 * ({@code -e part fields} or {@code -e part list}). Each check is one status line,
 * {@code check=<ok|FAIL|SKIP> <name> <detail>}; a detail holds fixed words and numbers, never a text
 * from the screen. The script holds the list of names and fails a name that never came.
 */
public final class AccessibilityCheck extends Instrumentation {
    /** A check this phone gives no way to run. */
    private static final class NotPossible extends RuntimeException {
        private static final long serialVersionUID = 1L;

        NotPossible(String message) {
            super(message);
        }
    }

    private static final long PART_LIMIT_MS = 40_000;
    /** Fewer nodes than the Fields page shows on the smallest phone: a title, fields, buttons. */
    private static final int MIN_NODES = 12;
    private static final int MIN_ROWS = 1_000;
    private static final String TYPED = "ab cd";
    /** Made up for this check; it is no one's password. */
    private static final String MADE_UP_SECRET = "qz7kw9xv";
    /** This many of the secret's characters in a row count as a leak. */
    private static final int LEAK_CHARS = 3;
    private static final char BULLET = '\u2022';
    private static final String ROLE_DESCRIPTION = "AccessibilityNodeInfo.roleDescription";
    private static final int SET_PROGRESS = android.R.id.accessibilityActionSetProgress;

    private String part = "";
    private Screen screen;

    @Override
    public void onCreate(Bundle arguments) {
        super.onCreate(arguments);
        part = Screen.orEmpty(arguments.getString("part"));
        start();
    }

    @Override
    public void onStart() {
        super.onStart();
        // Other accessibility services stay as they are.
        UiAutomation automation =
                getUiAutomation(UiAutomation.FLAG_DONT_SUPPRESS_ACCESSIBILITY_SERVICES);
        if (automation != null) {
            screen = new Screen(automation, PART_LIMIT_MS);
            if (part.equals("fields")) fieldsPart();
            if (part.equals("list")) listPart();
        }
        finish(Activity.RESULT_OK, new Bundle());
    }

    private void fieldsPart() {
        check("fields-window", this::fieldsWindow);
        check("tree-size", this::treeSize);
        check("tree-ends", this::treeEnds);
        check("tree-roles", this::treeRoles);
        check("tree-bounds", this::treeBounds);
        check("tree-links", this::treeLinks);
        check("reader-focus", this::readerFocus);
        check("refused-click", this::refusedClick);
        check("hit-test", this::hitTest);
        check("input-focus", this::inputFocus);
        check("event-text", this::typeText);
        check("set-selection", this::setSelection);
        check("move-by-character", this::moveByCharacter);
        check("refused-selection", this::refusedSelection);
        check("password-masked", this::passwordMasked);
        check("event-no-password", this::eventsHoldNoPassword);
        check("click-button", this::clickButton);
        check("set-progress", this::setProgress);
    }

    private void listPart() {
        check("list-window", this::listWindow);
        check("list-collection", this::listCollection);
        check("refused-scroll", this::refusedScroll);
        check("scroll-forward", this::scrollForward);
        check("scroll-back", this::scrollBack);
        check("click-checkbox", this::clickCheckbox);
    }

    /** Runs one check and reports it. An exception's message is not reported: it can hold text. */
    private void check(String name, Supplier<String> body) {
        String result;
        try {
            result = "ok " + name + " " + body.get();
        } catch (Screen.Failed failed) {
            result = "FAIL " + name + " " + failed.getMessage();
        } catch (Screen.OtherWindow other) {
            result = "FAIL " + name + " the gallery is not the window in front, " + other.getMessage();
        } catch (NotPossible not) {
            result = "SKIP " + name + " " + not.getMessage();
        } catch (RuntimeException other) {
            result = "FAIL " + name + " " + other.getClass().getSimpleName();
        }
        Bundle status = new Bundle();
        status.putString("check", result);
        sendStatus(0, status);
    }

    // --- The tree ---

    private String fieldsWindow() {
        awaitWindow(() -> screen.look("Name", AccessibilityNodeInfo::isEditable) != null);
        return "the Fields page is in front";
    }

    /** Waits for the page {@code shows} tells of, then until two readings are the same size. */
    private void awaitWindow(Supplier<Boolean> shows) {
        boolean shown =
                screen.within(
                        () -> {
                            try {
                                return shows.get();
                            } catch (Screen.OtherWindow notYet) {
                                return false;
                            }
                        });
        if (!shown) screen.front();
        Screen.require(shown, "the page did not show");
        int[] last = {-1};
        screen.await(
                "the page never came to rest",
                () -> {
                    int size = screen.read().nodes.size();
                    boolean same = size == last[0];
                    last[0] = size;
                    return same;
                });
    }

    private String treeSize() {
        int size = screen.read().nodes.size();
        Screen.require(size >= MIN_NODES, size + " nodes, under " + MIN_NODES);
        return size + " nodes";
    }

    private String treeEnds() {
        Screen.Tree tree = screen.read();
        Screen.require(!tree.cut, "the walk hit its limit of nodes");
        Screen.require(tree.repeated == 0, tree.repeated + " nodes reached twice");
        return "each node reached once";
    }

    private String treeRoles() {
        int clickable = 0;
        int nameless = 0;
        for (AccessibilityNodeInfo node : screen.read().nodes) {
            if (!Screen.isClickable(node)) continue;
            clickable++;
            if (!hasRole(node)) nameless++;
        }
        Screen.require(clickable > 0, "no clickable node");
        Screen.require(nameless == 0, nameless + " clickable nodes have no role");
        return clickable + " clickable nodes, each with a role";
    }

    /** A widget's class, a role description (a tab) or a place in a collection (a list's row). */
    private static boolean hasRole(AccessibilityNodeInfo node) {
        String name = Screen.orEmpty(node.getClassName());
        boolean widget = !name.isEmpty() && !name.equals("android.view.View");
        return widget
                || node.getCollectionItemInfo() != null
                || node.getExtras().getCharSequence(ROLE_DESCRIPTION) != null;
    }

    private String treeBounds() {
        Screen.Tree tree = screen.read();
        Rect window = Screen.bounds(tree.nodes.get(0));
        Screen.require(!window.isEmpty(), "the window has no size");
        // A box's edges are cut to whole pixels.
        window.inset(-1, -1);
        int outside = 0;
        for (AccessibilityNodeInfo node : tree.nodes) {
            Rect box = Screen.bounds(node);
            boolean ordered = box.left <= box.right && box.top <= box.bottom;
            boolean inside =
                    box.left >= window.left
                            && box.top >= window.top
                            && box.right <= window.right
                            && box.bottom <= window.bottom;
            if (!ordered || !inside) outside++;
        }
        Screen.require(outside == 0, outside + " of " + tree.nodes.size() + " boxes outside");
        return tree.nodes.size() + " boxes inside the window";
    }

    private String treeLinks() {
        Screen.Tree tree = screen.read();
        int wrong = 0;
        int noParent = 0;
        for (int at = 1; at < tree.nodes.size(); at++) {
            AccessibilityNodeInfo parent = tree.nodes.get(at).getParent();
            if (parent == null) {
                noParent++;
            } else if (!parent.equals(tree.nodes.get(tree.parents.get(at)))) {
                wrong++;
            }
        }
        Screen.require(tree.missing == 0, tree.missing + " children gave no answer");
        Screen.require(wrong == 0, wrong + " nodes name another parent");
        // The adapter names no parent for the app's view itself, the root of its own tree.
        Screen.require(noParent <= 1, noParent + " nodes name no parent");
        return "each child names its parent, " + noParent + " without one";
    }

    // --- Focus, hit test and refusals ---

    private String readerFocus() {
        AccessibilityNodeInfo name = screen.find("Name", AccessibilityNodeInfo::isEditable);
        int mark = screen.mark();
        Screen.require(
                screen.act(name, AccessibilityNodeInfo.ACTION_ACCESSIBILITY_FOCUS, null),
                "focus was refused");
        screen.await("not focused", () -> Screen.again(name).isAccessibilityFocused());
        AccessibilityNodeInfo found =
                screen.automation.findFocus(AccessibilityNodeInfo.FOCUS_ACCESSIBILITY);
        Screen.require(name.equals(found), "findFocus gave another node");
        screen.awaitEvent(
                "focused", mark, AccessibilityEvent.TYPE_VIEW_ACCESSIBILITY_FOCUSED, e -> true);
        Screen.require(
                screen.act(name, AccessibilityNodeInfo.ACTION_CLEAR_ACCESSIBILITY_FOCUS, null),
                "clear was refused");
        screen.await("still focused", () -> !Screen.again(name).isAccessibilityFocused());
        return "set, found and cleared";
    }

    private String refusedClick() {
        AccessibilityNodeInfo off = disabledButton();
        Screen.require(!off.isEnabled(), "the button is not disabled");
        int mark = screen.mark();
        Screen.require(
                !screen.act(off, AccessibilityNodeInfo.ACTION_CLICK, null),
                "a click on a disabled button returned true");
        Screen.again(off);
        Screen.require(
                screen.heard(mark, AccessibilityEvent.TYPE_VIEW_CLICKED, e -> true) == null,
                "a refused click sent an event");
        return "false, and the node still answers";
    }

    /** Continue, disabled while the email and the password are empty. */
    private AccessibilityNodeInfo disabledButton() {
        return screen.find("Continue", node -> !node.isEditable());
    }

    /**
     * A finger over a button, sent as the hover touch exploration sends. Touch exploration is on for
     * this check alone; Android turns it off by itself if this process dies.
     */
    private String hitTest() {
        AccessibilityNodeInfo button = disabledButton();
        int mark = screen.mark();
        touchExploration(true);
        try {
            AccessibilityManager manager = getContext().getSystemService(AccessibilityManager.class);
            if (!screen.within(manager::isTouchExplorationEnabled)) {
                throw new NotPossible("Android did not turn touch exploration on");
            }
            hoverOver(button, mark);
            screen.awaitEvent(
                    "hover exit",
                    mark,
                    AccessibilityEvent.TYPE_VIEW_HOVER_EXIT,
                    e -> button.equals(e.getSource()));
        } finally {
            touchExploration(false);
        }
        return "the button under the finger answered";
    }

    /** The app learns of touch exploration a moment later, so the finger moves until it answers. */
    private void hoverOver(AccessibilityNodeInfo button, int mark) {
        Rect box = Screen.bounds(button);
        long start = SystemClock.uptimeMillis();
        Screen.require(
                screen.hover(MotionEvent.ACTION_HOVER_ENTER, start, box), "the hover was refused");
        try {
            screen.await(
                    "no hover event from the button",
                    () -> {
                        screen.hover(MotionEvent.ACTION_HOVER_MOVE, start, box);
                        return screen.heard(
                                        mark,
                                        AccessibilityEvent.TYPE_VIEW_HOVER_ENTER,
                                        e -> button.equals(e.getSource()))
                                != null;
                    });
        } finally {
            screen.hover(MotionEvent.ACTION_HOVER_EXIT, start, box);
        }
    }

    private void touchExploration(boolean on) {
        AccessibilityServiceInfo info = screen.automation.getServiceInfo();
        Screen.require(info != null, "no service info");
        int flag = AccessibilityServiceInfo.FLAG_REQUEST_TOUCH_EXPLORATION_MODE;
        info.flags = on ? info.flags | flag : info.flags & ~flag;
        screen.automation.setServiceInfo(info);
    }

    private String inputFocus() {
        AccessibilityNodeInfo name = focusField("Name");
        AccessibilityNodeInfo found =
                screen.automation.findFocus(AccessibilityNodeInfo.FOCUS_INPUT);
        Screen.require(name.equals(found), "findFocus gave another node");
        return "the field has it, and findFocus gives the field";
    }

    private AccessibilityNodeInfo focusField(String hint) {
        AccessibilityNodeInfo field = screen.find(hint, AccessibilityNodeInfo::isEditable);
        if (!field.isFocused()) {
            Screen.require(
                    screen.act(field, AccessibilityNodeInfo.ACTION_FOCUS, null),
                    "focus was refused");
        }
        screen.await("the field is not focused", () -> Screen.again(field).isFocused());
        return field;
    }

    // --- Text ---

    private String typeText() {
        AccessibilityNodeInfo name = focusField("Name");
        int mark = screen.mark();
        screen.type(TYPED);
        screen.await(
                "the field does not hold what was typed",
                () -> TYPED.equalsIgnoreCase(Screen.orEmpty(Screen.again(name).getText())));
        screen.awaitEvent(
                "text",
                mark,
                AccessibilityEvent.TYPE_VIEW_TEXT_CHANGED,
                e -> e.getAddedCount() == 1 && TYPED.equalsIgnoreCase(String.join("", e.getText())));
        return TYPED.length() + " characters typed, the last one's event holds them";
    }

    private String setSelection() {
        AccessibilityNodeInfo name = focusField("Name");
        int mark = screen.mark();
        Screen.require(select(name, 0, 2), "a selection was refused");
        awaitSelection(name, 0, 2);
        screen.awaitEvent(
                "selection",
                mark,
                AccessibilityEvent.TYPE_VIEW_TEXT_SELECTION_CHANGED,
                e -> e.getFromIndex() == 0 && e.getToIndex() == 2);
        return "0 to 2";
    }

    private boolean select(AccessibilityNodeInfo field, int start, int end) {
        Bundle arguments = new Bundle();
        arguments.putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_START_INT, start);
        arguments.putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_END_INT, end);
        return screen.act(field, AccessibilityNodeInfo.ACTION_SET_SELECTION, arguments);
    }

    private void awaitSelection(AccessibilityNodeInfo field, int start, int end) {
        screen.await(
                "the selection is not " + start + " to " + end,
                () -> {
                    Screen.again(field);
                    return field.getTextSelectionStart() == start
                            && field.getTextSelectionEnd() == end;
                });
    }

    private String moveByCharacter() {
        AccessibilityNodeInfo name = focusField("Name");
        Screen.require(select(name, 2, 2), "a caret move was refused");
        awaitSelection(name, 2, 2);
        int mark = screen.mark();
        move(name, AccessibilityNodeInfo.ACTION_NEXT_AT_MOVEMENT_GRANULARITY, false);
        awaitSelection(name, 3, 3);
        screen.awaitEvent(
                "traversed",
                mark,
                AccessibilityEvent.TYPE_VIEW_TEXT_TRAVERSED_AT_MOVEMENT_GRANULARITY,
                e -> e.getFromIndex() == 2 && e.getToIndex() == 3);
        move(name, AccessibilityNodeInfo.ACTION_PREVIOUS_AT_MOVEMENT_GRANULARITY, false);
        awaitSelection(name, 2, 2);
        move(name, AccessibilityNodeInfo.ACTION_NEXT_AT_MOVEMENT_GRANULARITY, true);
        awaitSelection(name, 2, 3);
        return "next, previous, and next with the selection extended";
    }

    private void move(AccessibilityNodeInfo field, int action, boolean extend) {
        Bundle arguments = new Bundle();
        arguments.putInt(
                AccessibilityNodeInfo.ACTION_ARGUMENT_MOVEMENT_GRANULARITY_INT,
                AccessibilityNodeInfo.MOVEMENT_GRANULARITY_CHARACTER);
        arguments.putBoolean(
                AccessibilityNodeInfo.ACTION_ARGUMENT_EXTEND_SELECTION_BOOLEAN, extend);
        Screen.require(screen.act(field, action, arguments), "a move was refused");
    }

    private String refusedSelection() {
        AccessibilityNodeInfo name = focusField("Name");
        Screen.require(select(name, 1, 1), "a caret move was refused");
        awaitSelection(name, 1, 1);
        Screen.require(!select(name, 0, 10_000), "a selection past the text returned true");
        Screen.require(
                !screen.act(name, AccessibilityNodeInfo.ACTION_NEXT_AT_MOVEMENT_GRANULARITY, null),
                "a move with no granularity returned true");
        awaitSelection(name, 1, 1);
        return "false twice, and the caret stayed";
    }

    // --- The password ---

    private int passwordMark = -1;

    private String passwordMasked() {
        AccessibilityNodeInfo password = focusField("Password");
        Screen.require(password.isPassword(), "isPassword is false");
        int mark = screen.mark();
        screen.type(MADE_UP_SECRET);
        screen.await(
                "the field does not hold one bullet for each character",
                () -> isBullets(Screen.orEmpty(Screen.again(password).getText())));
        Screen.require(password.isPassword(), "isPassword is false after typing");
        passwordMark = mark;
        List<AccessibilityNodeInfo> nodes = screen.read().nodes;
        for (AccessibilityNodeInfo node : nodes) {
            Screen.require(!leaks(Screen.texts(node)), "a node holds what was typed");
        }
        return "isPassword, bullets only, and none of " + nodes.size() + " nodes holds it";
    }

    private static boolean isBullets(String text) {
        return text.length() == MADE_UP_SECRET.length()
                && text.chars().allMatch(c -> c == BULLET);
    }

    private static boolean leaks(List<CharSequence> texts) {
        for (CharSequence text : texts) {
            String said = Screen.orEmpty(text).toLowerCase(Locale.ROOT);
            for (int at = 0; at + LEAK_CHARS <= MADE_UP_SECRET.length(); at++) {
                if (said.contains(MADE_UP_SECRET.substring(at, at + LEAK_CHARS))) return true;
            }
        }
        return false;
    }

    private String eventsHoldNoPassword() {
        Screen.require(passwordMark >= 0, "the password was not typed");
        int mark = passwordMark;
        // Without the field's own events this check would hold for nothing.
        screen.awaitEvent(
                "password text",
                mark,
                AccessibilityEvent.TYPE_VIEW_TEXT_CHANGED,
                e -> isBullets(String.join("", e.getText())));
        List<AccessibilityEvent> events = screen.since(mark);
        for (AccessibilityEvent event : events) {
            Screen.require(!leaks(Screen.texts(event)), "an event holds what was typed");
        }
        return "none of " + events.size() + " events holds it";
    }

    // --- Controls ---

    private String clickButton() {
        AccessibilityNodeInfo button = screen.find("Disable", Screen::isClickable);
        int mark = screen.mark();
        Screen.require(
                screen.act(button, AccessibilityNodeInfo.ACTION_CLICK, null),
                "a click was refused");
        screen.await(
                "the button's name did not change", () -> Screen.isNamed(Screen.again(button), "Enable"));
        screen.awaitEvent(
                "click",
                mark,
                AccessibilityEvent.TYPE_VIEW_CLICKED,
                e -> button.equals(e.getSource()));
        return "its name changed, and its event came";
    }

    private String setProgress() {
        AccessibilityNodeInfo slider = screen.find("Number", node -> node.getRangeInfo() != null);
        int mark = screen.mark();
        Bundle arguments = new Bundle();
        arguments.putFloat(AccessibilityNodeInfo.ACTION_ARGUMENT_PROGRESS_VALUE, 8f);
        Screen.require(screen.act(slider, SET_PROGRESS, arguments), "a value was refused");
        awaitValue(slider, 8);
        screen.awaitEvent(
                "value",
                mark,
                AccessibilityEvent.TYPE_VIEW_SCROLLED,
                e -> slider.equals(e.getSource()));
        Screen.require(
                screen.act(slider, AccessibilityNodeInfo.ACTION_SCROLL_FORWARD, null),
                "a step was refused");
        awaitValue(slider, 9);
        return "set to 8, then a step to 9";
    }

    private void awaitValue(AccessibilityNodeInfo slider, int value) {
        screen.await(
                "the value is not " + value,
                () -> {
                    RangeInfo range = Screen.again(slider).getRangeInfo();
                    return range != null
                            && Math.round(range.getCurrent()) == value
                            && Screen.orEmpty(slider.getStateDescription())
                                    .equals(Integer.toString(value));
                });
    }

    // --- The list ---

    private String listWindow() {
        awaitWindow(() -> list(screen.read()) != null);
        return "the List page is in front";
    }

    /** The page's long list, or null. */
    private static AccessibilityNodeInfo list(Screen.Tree tree) {
        for (AccessibilityNodeInfo node : tree.nodes) {
            CollectionInfo size = node.getCollectionInfo();
            if (size != null && size.getRowCount() >= MIN_ROWS) return node;
        }
        return null;
    }

    /** The lowest row the list shows, -1 for none. */
    private int firstRow() {
        Screen.Tree tree = screen.read();
        AccessibilityNodeInfo list = list(tree);
        int first = -1;
        for (int at = 0; list != null && at < tree.nodes.size(); at++) {
            CollectionItemInfo item = tree.nodes.get(at).getCollectionItemInfo();
            if (item == null || !tree.isUnder(at, list)) continue;
            if (first < 0 || item.getRowIndex() < first) first = item.getRowIndex();
        }
        return first;
    }

    private String listCollection() {
        AccessibilityNodeInfo list = list(screen.read());
        Screen.require(list != null, "no list");
        Screen.require(firstRow() == 0, "the first row is not row 0");
        return list.getCollectionInfo().getRowCount() + " rows, from row 0";
    }

    private AccessibilityNodeInfo listScroller() {
        AccessibilityNodeInfo scroller = screen.scroller();
        Screen.require(scroller != null, "nothing scrolls");
        return scroller;
    }

    private String refusedScroll() {
        AccessibilityNodeInfo scroller = listScroller();
        Screen.require(
                !screen.act(scroller, AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD, null),
                "a scroll back at the top returned true");
        Screen.again(scroller);
        return "false at the top, and the node still answers";
    }

    private String scrollForward() {
        int mark = screen.mark();
        Screen.require(
                screen.act(listScroller(), AccessibilityNodeInfo.ACTION_SCROLL_FORWARD, null),
                "a scroll was refused");
        screen.await("the rows did not move", () -> firstRow() > 0);
        screen.awaitEvent(
                "scroll",
                mark,
                AccessibilityEvent.TYPE_VIEW_SCROLLED,
                e -> e.getScrollY() > 0 && e.getScrollDeltaY() > 0);
        return "the rows moved, and the event came";
    }

    private String scrollBack() {
        Screen.require(
                screen.act(listScroller(), AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD, null),
                "a scroll was refused");
        screen.await("the rows did not move back", () -> firstRow() == 0);
        return "row 0 again";
    }

    /** On the Widgets page: the wide layout shows its row beside the list, a phone after Back. */
    private String clickCheckbox() {
        if (screen.look("Widgets", Screen::isClickable) == null) {
            screen.back();
            screen.await("Back did not leave the list", () -> list(screen.read()) == null);
        }
        AccessibilityNodeInfo row = screen.find("Widgets", Screen::isClickable);
        Screen.require(
                screen.act(row, AccessibilityNodeInfo.ACTION_CLICK, null),
                "a click on a row was refused");
        screen.await("the Widgets page did not open", () -> screen.look("Star", n -> true) != null);
        AccessibilityNodeInfo box = screen.find("Unchecked", AccessibilityNodeInfo::isCheckable);
        Screen.require(!isChecked(box), "the box starts checked");
        Screen.require(
                screen.act(box, AccessibilityNodeInfo.ACTION_CLICK, null), "a click was refused");
        screen.await("the box is not checked", () -> isChecked(Screen.again(box)));
        return "checked after a click";
    }

    /** From API 36 a node has three checked states, and the call that knew two is deprecated. */
    @SuppressWarnings("deprecation")
    private static boolean isChecked(AccessibilityNodeInfo node) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.BAKLAVA) {
            return node.getChecked() == AccessibilityNodeInfo.CHECKED_STATE_TRUE;
        }
        return node.isChecked();
    }
}
