package dev.framebind.composetwin

import android.content.ActivityNotFoundException

enum class Sample { PROGRESS, JOURNEY, COUNTDOWN }

enum class LockChoice(val words: String) {
    HIDDEN("hidden"),
    PUBLIC_TITLE("public title"),
    SHOWN("shown"),
}

data class LiveSegment(val length: Int, val argb: Int)

data class LivePoint(val position: Int, val argb: Int)

sealed interface LiveProgress {
    data class Determinate(val value: Int, val max: Int) : LiveProgress

    data class Journey(
        val value: Int,
        val segments: List<LiveSegment>,
        val points: List<LivePoint>,
    ) : LiveProgress
}

data class LiveContent(
    val title: String,
    val text: String,
    val chipText: String?,
    val progress: LiveProgress?,
    val countdownMs: Long?,
    val lock: LockChoice,
)

enum class LiveVisibility { SECRET, PRIVATE, PUBLIC }

enum class LiveCategory { PROGRESS, STOPWATCH }

data class PlanSegment(val length: Int, val argb: Int?)

sealed interface PlanBar {
    data object None : PlanBar

    data class Plain(val max: Int, val value: Int) : PlanBar

    data class Styled(
        val value: Int,
        val segments: List<PlanSegment>,
        val points: List<LivePoint>,
    ) : PlanBar
}

data class LivePlan(
    val title: String,
    val text: String,
    val chipText: String?,
    val bar: PlanBar,
    val countdownMs: Long?,
    val visibility: LiveVisibility,
    val publicTitle: String?,
    val category: LiveCategory,
    val timeoutMs: Long,
    val requestPromotion: Boolean,
)

enum class Promotion(val line: String) {
    PROMOTED("shown, promoted"),
    REQUESTED("shown, promotion requested"),
    NOT_ALLOWED("shown, promotion not allowed"),
    UNSUPPORTED("shown, promotion unsupported"),
}

enum class Refusal(val line: String) {
    NOTIFICATIONS_OFF("refused: notifications off"),
    CHANNEL_OFF("refused: channel off"),
    FAILED("refused: failed"),
}

sealed interface LiveState {
    data object Starting : LiveState

    data class Shown(val promotion: Promotion) : LiveState

    data class Refused(val refusal: Refusal) : LiveState

    data object Removed : LiveState

    data object Ended : LiveState
}

enum class PromotionAccess(val line: String) {
    ALLOWED("allowed"),
    NOT_ALLOWED("not allowed"),
    UNSUPPORTED("unsupported"),
}

enum class SettingsOutcome(val line: String) {
    OPENED("opened"),
    NO_PAGE("no such page on this phone"),
    FAILED("plugin error -1"),
}

object LiveUpdateModel {
    const val PROGRESS_TITLE = "Sample progress"
    const val JOURNEY_TITLE = "Sample journey"
    const val COUNTDOWN_TITLE = "Sample countdown"
    const val SAMPLE_TEXT = "Fixed sample text from the gallery"
    const val PUBLIC_TITLE = "Sample public title"
    const val BAR_END = 100
    const val STEP = 10

    const val AUTO_STEP = 1
    const val SEGMENT_LENGTH = BAR_END / 4
    const val COUNTDOWN_MS = 600_000L
    const val AUTO_STEP_MS = 1_000L
    const val MIN_UPDATE_INTERVAL_MS = 1_000L
    const val DEFAULT_STALE_AFTER_MS = 120_000L
    const val COUNTDOWN_GRACE_MS = 60_000L
    const val PROMOTION_API = 36
    const val NOT_STARTED = "not started"
    const val ACCESS_UNREAD = "not read yet"
    const val PAGE_UNOPENED = "not opened yet"

    private val journeyPoints = listOf(SEGMENT_LENGTH, 3 * SEGMENT_LENGTH)

    private val journeyColors = listOf(
        0xFF1E88E5.toInt(),
        0xFF43A047.toInt(),
        0xFFFB8C00.toInt(),
        0xFF8E24AA.toInt(),
    )

    private const val WHITE = -1

    fun content(sample: Sample, value: Int, lock: LockChoice): LiveContent = when (sample) {
        Sample.PROGRESS -> LiveContent(
            PROGRESS_TITLE, SAMPLE_TEXT, "$value%",
            LiveProgress.Determinate(value, BAR_END), null, lock,
        )
        Sample.JOURNEY -> LiveContent(
            JOURNEY_TITLE, SAMPLE_TEXT, "$value%", journey(value), null, lock,
        )
        Sample.COUNTDOWN -> LiveContent(
            COUNTDOWN_TITLE, SAMPLE_TEXT, null, null, COUNTDOWN_MS, lock,
        )
    }

    private fun journey(value: Int) = LiveProgress.Journey(
        value,
        journeyColors.map { LiveSegment(SEGMENT_LENGTH, it) },
        journeyPoints.map { LivePoint(it, WHITE) },
    )

    fun nextValue(value: Int, by: Int = STEP): Int = minOf(value + by, BAR_END)

    fun plan(content: LiveContent, platformLevel: Int): LivePlan {
        val promotes = platformLevel >= PROMOTION_API
        return LivePlan(
            title = content.title,
            text = content.text,
            chipText = if (promotes) content.chipText else null,
            bar = bar(content.progress, promotes),
            countdownMs = content.countdownMs,
            visibility = when (content.lock) {
                LockChoice.HIDDEN -> LiveVisibility.SECRET
                LockChoice.PUBLIC_TITLE -> LiveVisibility.PRIVATE
                LockChoice.SHOWN -> LiveVisibility.PUBLIC
            },
            publicTitle = if (content.lock == LockChoice.PUBLIC_TITLE) PUBLIC_TITLE else null,
            category = if (content.countdownMs != null) {
                LiveCategory.STOPWATCH
            } else {
                LiveCategory.PROGRESS
            },
            timeoutMs = timeoutMs(content),
            requestPromotion = promotes,
        )
    }

    private fun bar(progress: LiveProgress?, styled: Boolean): PlanBar = when (progress) {
        null -> PlanBar.None
        is LiveProgress.Determinate ->
            if (styled) {
                PlanBar.Styled(progress.value, listOf(PlanSegment(progress.max, null)), emptyList())
            } else {
                PlanBar.Plain(progress.max, progress.value)
            }
        is LiveProgress.Journey ->
            if (styled) {
                PlanBar.Styled(
                    progress.value,
                    progress.segments.map { PlanSegment(it.length, it.argb) },
                    progress.points,
                )
            } else {
                PlanBar.Plain(progress.segments.sumOf { it.length }, progress.value)
            }
    }

    fun timeoutMs(content: LiveContent): Long {
        val countdown = content.countdownMs ?: return DEFAULT_STALE_AFTER_MS
        return maxOf(DEFAULT_STALE_AFTER_MS, countdown + COUNTDOWN_GRACE_MS)
    }

    fun promotionOf(
        previousCopyPromoted: Boolean,
        platformLevel: Int,
        canPostPromoted: () -> Boolean,
    ): Promotion = when {
        previousCopyPromoted -> Promotion.PROMOTED
        platformLevel < PROMOTION_API -> Promotion.UNSUPPORTED
        !canPostPromoted() -> Promotion.NOT_ALLOWED
        else -> Promotion.REQUESTED
    }

    fun stateText(state: LiveState): String = when (state) {
        LiveState.Starting -> "starting"
        is LiveState.Shown -> state.promotion.line
        is LiveState.Refused -> state.refusal.line
        LiveState.Removed -> "removed from the shade"
        LiveState.Ended -> "ended"
    }

    fun resultLines(
        state: String,
        lock: LockChoice,
        autoOn: Boolean,
        access: String,
        page: String,
    ): List<String> = listOf(state, lock.words, if (autoOn) "on" else "off", access, page)

    fun accessText(notifications: Boolean, promotion: PromotionAccess, platformLevel: Int): String =
        "notifications ${if (notifications) "on" else "off"}, promotion ${promotion.line}, " +
            "platform level $platformLevel"

    fun openSettings(platformLevel: Int, start: () -> Unit): SettingsOutcome {
        if (platformLevel < PROMOTION_API) return SettingsOutcome.NO_PAGE
        return try {
            start()
            SettingsOutcome.OPENED
        } catch (e: ActivityNotFoundException) {
            SettingsOutcome.NO_PAGE
        } catch (e: RuntimeException) {
            SettingsOutcome.FAILED
        }
    }
}
