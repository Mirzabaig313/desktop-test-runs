package dev.framebind.lab.energy

import android.app.Instrumentation
import android.content.pm.PackageManager
import android.graphics.PointF
import android.graphics.Rect

/** One app of the Live Updates probes: what starts it and how its Live update page is reached. */
internal class LiveUpdateApp(
    val label: String,
    val packageName: String,
    val property: String,
    val openExtra: String?,
    val viaPlugins: Boolean,
)

/** The positions of the buttons a round taps, in screen pixels. */
internal class LiveUpdateButtons(val start: PointF, val advance: PointF)

/**
 * What a Live Updates probe does with an app's page with the accessibility connection on: holds
 * the notification permission (granted with `pm grant` where the app lacks it, so no dialog), opens
 * the page, and finds Start and Advance wherever they sit when both are wholly on screen and clear
 * of the status and navigation bars. [outputDir] is where the grant's own output is kept.
 */
internal class LiveUpdatePage(
    instrumentation: Instrumentation,
    private val shell: ProbeShell,
    private val automation: AutomationSwitch,
    private val outputDir: String,
) {
    private val appContext = instrumentation.targetContext
    private val control = GalleryControl(appContext)
    private val reader = ScreenReader { automation.roots() }
    private val steps = ScreenSteps(reader, ::newInput)

    /** The edges of the screen the buttons must stay clear of: the status and navigation bars. */
    private val topLimitPx = systemBarPx("status_bar_height")
    private val bottomLimitPx = appContext.resources.displayMetrics.heightPixels -
        systemBarPx("navigation_bar_height")

    fun newInput(): ProbeInput {
        val metrics = appContext.resources.displayMetrics
        return ProbeInput({ automation.current }, metrics.widthPixels, metrics.heightPixels)
    }

    fun hasPermission(packageName: String): Boolean =
        appContext.packageManager.checkPermission(PERMISSION, packageName) ==
            PackageManager.PERMISSION_GRANTED

    /**
     * `pm grant`, in the plain shell form first (a `cmd` call reaches the system there where a
     * script in `sh` may not) and then through `sh`; true when the permission reads as held.
     */
    fun grant(packageName: String, prefix: String): Boolean {
        val output = shell.runPlain("pm grant $packageName $PERMISSION")
        shell.writeText(outputDir, "$prefix-grant-output.txt", output)
        if (hasPermission(packageName)) return true
        shell.run("pm grant $packageName $PERMISSION")
        return hasPermission(packageName)
    }

    /** Puts the permission back to denied; the line says whether it reads as denied again. */
    fun revoke(packageName: String): String {
        shell.runPlain("pm revoke $packageName $PERMISSION")
        if (hasPermission(packageName)) shell.run("pm revoke $packageName $PERMISSION")
        return "permission_restored=${if (hasPermission(packageName)) 0 else 1}"
    }

    /** Starts the app and opens its Live update page; false when it did not come up. */
    fun open(app: LiveUpdateApp, prefix: String, log: StringBuilder): Boolean {
        val extras = app.openExtra?.let { mapOf("open" to it) } ?: emptyMap()
        val activity = "${app.packageName}.MainActivity"
        val error = control.startActivity(app.packageName, activity, extras)
        if (error != null) {
            shell.writeText(outputDir, "$prefix-start-error.txt", error)
            log.appendLine("start_threw=1")
            return false
        }
        Thread.sleep(START_SETTLE_MS)
        return !app.viaPlugins || openPluginsPage(log)
    }

    /** Where "Start" is now, or null when it is not wholly on screen and clear of the bars. */
    fun findStart(): PointF? = findClear("Start")

    /** Where "Advance" is now, or null when it is not wholly on screen and clear of the bars. */
    fun findAdvance(): PointF? = findClear("Advance")

    private fun findClear(label: String): PointF? =
        reader.findNamed(label)?.takeIf { isClear(it.bounds) }?.let(::pointOf)

    /**
     * Drags the page until Start and Advance are both on screen and clear of the system bars,
     * wherever they sit: the page is moved only when one of them is not. Logs the drags used.
     */
    fun bringButtonsIntoView(log: StringBuilder, pastDeadline: () -> Boolean): LiveUpdateButtons? {
        val input = newInput()
        var drags = 0
        var sighting = lookForButtons()
        while (sighting.buttons == null && drags < MAX_SCROLLS && !pastDeadline()) {
            dragPage(input, revealAbove = sighting.aboveBars)
            drags++
            sighting = lookForButtons()
        }
        log.appendLine("scroll_drags=$drags")
        return sighting.buttons
    }

    /** What one look at the screen shows of the two buttons. */
    private class Sighting(val buttons: LiveUpdateButtons?, val aboveBars: Boolean)

    private fun lookForButtons(): Sighting {
        val start = reader.findNamed("Start")
        val advance = reader.findNamed("Advance")
        val buttons = if (start != null && advance != null &&
            isClear(start.bounds) && isClear(advance.bounds)
        ) {
            LiveUpdateButtons(pointOf(start), pointOf(advance))
        } else {
            null
        }
        val aboveBars = listOfNotNull(start, advance).any { it.bounds.top < topLimitPx }
        return Sighting(buttons, aboveBars)
    }

    /** Taps "Plugins" on the gallery's Home page. */
    private fun openPluginsPage(log: StringBuilder): Boolean {
        if (steps.waitFor("Plugins", log, "plugins") == null) return false
        val point = bringIntoView("Plugins")
        if (point == null) {
            log.appendLine("plugins_tap_skipped=1")
            return false
        }
        newInput().tap(point)
        Thread.sleep(PAGE_SETTLE_MS)
        return true
    }

    /**
     * Drags the page until the node labelled [label] has its centre between [HOME_BAND_TOP] and
     * [HOME_BAND_BOTTOM] of the screen height and returns that point; null after [MAX_SCROLLS]
     * tries. A node above the band is brought down with a drag down, any other miss with a drag up.
     */
    private fun bringIntoView(label: String): PointF? {
        val height = appContext.resources.displayMetrics.heightPixels
        val input = newInput()
        repeat(MAX_SCROLLS) {
            val point = reader.findNamed(label)?.let(::pointOf)
            val inBand = point != null &&
                point.y >= height * HOME_BAND_TOP && point.y <= height * HOME_BAND_BOTTOM
            if (inBand) return point
            dragPage(input, revealAbove = point != null && point.y < height * HOME_BAND_TOP)
        }
        return null
    }

    /**
     * One drag of about a third of the screen: down to show what is above, otherwise up. The
     * finger rests before it lifts, so the page does not coast on.
     */
    private fun dragPage(input: ProbeInput, revealAbove: Boolean) {
        if (revealAbove) {
            input.drag(SCROLL_LOW, SCROLL_HIGH, SCROLL_MS)
        } else {
            input.drag(SCROLL_HIGH, SCROLL_LOW, SCROLL_MS)
        }
        Thread.sleep(SCROLL_SETTLE_MS)
    }

    private fun pointOf(found: ScreenReader.Found) =
        PointF(found.bounds.exactCenterX(), found.bounds.exactCenterY())

    /** True when the node lies wholly on screen and clear of the status and navigation bars. */
    private fun isClear(bounds: Rect): Boolean {
        val metrics = appContext.resources.displayMetrics
        return bounds.top >= topLimitPx && bounds.bottom <= bottomLimitPx &&
            bounds.left >= 0 && bounds.right <= metrics.widthPixels
    }

    private fun systemBarPx(name: String): Int {
        val id = appContext.resources.getIdentifier(name, "dimen", "android")
        return if (id > 0) appContext.resources.getDimensionPixelSize(id) else 0
    }

    private companion object {
        const val PERMISSION = "android.permission.POST_NOTIFICATIONS"

        /** Where the "Plugins" button on Home is taken: between these fractions of the height. */
        const val HOME_BAND_TOP = 0.10f
        const val HOME_BAND_BOTTOM = 0.85f

        const val MAX_SCROLLS = 10
        const val SCROLL_HIGH = 0.70f
        const val SCROLL_LOW = 0.40f

        /** A drag of this length moves the page by about a third; it rests before it lifts. */
        const val SCROLL_MS = 300L
        const val SCROLL_SETTLE_MS = 800L

        const val START_SETTLE_MS = 3_000L
        const val PAGE_SETTLE_MS = 2_000L
    }
}
