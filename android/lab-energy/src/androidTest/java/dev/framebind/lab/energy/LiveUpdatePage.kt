package dev.framebind.lab.energy

import android.app.Instrumentation
import android.content.pm.PackageManager
import android.graphics.PointF
import android.graphics.Rect

internal class LiveUpdateApp(
    val label: String,
    val packageName: String,
    val property: String,
    val openExtra: String?,
    val viaPlugins: Boolean,
)

internal class LiveUpdateButtons(val start: PointF, val advance: PointF)

/**
 * Holds the notification permission (granted with `pm grant`, so no dialog), opens the Live update
 * page and finds Start and Advance.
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

    /** The plain shell form first, then through `sh`. */
    fun grant(packageName: String, prefix: String): Boolean {
        val output = shell.runPlain("pm grant $packageName $PERMISSION")
        shell.writeText(outputDir, "$prefix-grant-output.txt", output)
        if (hasPermission(packageName)) return true
        shell.run("pm grant $packageName $PERMISSION")
        return hasPermission(packageName)
    }

    fun revoke(packageName: String): String {
        shell.runPlain("pm revoke $packageName $PERMISSION")
        if (hasPermission(packageName)) shell.run("pm revoke $packageName $PERMISSION")
        return "permission_restored=${if (hasPermission(packageName)) 0 else 1}"
    }

    /** False if the page did not come up. */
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

    /** Null unless wholly on screen. */
    fun findStart(): PointF? = findClear("Start")

    /** Null unless wholly on screen. */
    fun findAdvance(): PointF? = findClear("Advance")

    private fun findClear(label: String): PointF? =
        reader.findNamed(label)?.takeIf { isClear(it.bounds) }?.let(::pointOf)

    /** Drags only while one of the two buttons is off screen. */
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

    /** Drags until the node is within the band. Null after [MAX_SCROLLS] tries. */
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

    /** The finger rests before lifting, so the page does not coast. */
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

        /** Fractions of the screen height. */
        const val HOME_BAND_TOP = 0.10f
        const val HOME_BAND_BOTTOM = 0.85f

        const val MAX_SCROLLS = 10
        const val SCROLL_HIGH = 0.70f
        const val SCROLL_LOW = 0.40f

        const val SCROLL_MS = 300L
        const val SCROLL_SETTLE_MS = 800L

        const val START_SETTLE_MS = 3_000L
        const val PAGE_SETTLE_MS = 2_000L
    }
}
