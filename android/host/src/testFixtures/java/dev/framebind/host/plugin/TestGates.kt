package dev.framebind.host.plugin

/**
 * Tests only (`:host`'s test fixtures; never in the app): a [PostGate] on the time of [app], which
 * passes while it waits. What waits is posted by [run], or, with [isInline], before the call that
 * gave it to the gate returns.
 */
class TestGate(private val app: FakeNotifyingApp, private val isInline: Boolean = false) {
    private val works = ArrayDeque<() -> Unit>()

    /** How many threads the gate asked for. */
    var threads = 0
        private set

    /** How long each wait was, in order. */
    val sleeps = ArrayList<Long>()

    /** Run after each millisecond of a wait, with nothing held. */
    var eachMs: () -> Unit = {}

    /** Run after each wait, with nothing held: what happens while a post waits. */
    var afterSleep: () -> Unit = {}

    private val time = object : GateTime {
        override fun nowMs() = app.nowMs

        override fun sleep(ms: Long) {
            sleeps += ms
            repeat(ms.toInt()) {
                app.advance(1)
                eachMs()
            }
            afterSleep()
        }
    }

    // The app's process is ten seconds old.
    val gate = PostGate(time, app.nowMs - 10_000) { work ->
        threads++
        if (isInline) work() else synchronized(works) { works += work }
    }

    /** Posts something else until the gate is busy: the next one waits for the next [run]. */
    fun fill() {
        repeat(MANY) { if (synchronized(works) { works.isEmpty() }) gate.enter(Other) }
        check(synchronized(works) { works.isNotEmpty() }) { "the gate lets everything through" }
        run()
    }

    private companion object {
        /** More than pass at once after any lull of a test. */
        const val MANY = 40
    }

    private object Other : GatedPost {
        override fun isMoot() = false
        override fun post(waitedMs: Long) = true
        override fun ended() = Unit
    }

    /** Runs the gate's thread, if there is one, until nothing waits. */
    fun run() {
        while (true) (synchronized(works) { works.removeFirstOrNull() } ?: return)()
    }
}
