package dev.framebind.host.plugin

/**
 * For tests: a [PostGate] on the time of [app], which moves while the gate waits. [run] makes the
 * posts that wait. With [isInline] they are made before the call that brought them returns.
 */
class TestGate(private val app: FakeNotifyingApp, private val isInline: Boolean = false) {
    private val works = ArrayDeque<() -> Unit>()

    /** How many threads the gate asked for. */
    var threads = 0
        private set

    /** How long each wait was, in order. */
    val sleeps = ArrayList<Long>()

    /** Runs after each millisecond of a wait. */
    var eachMs: () -> Unit = {}

    /** Runs after each wait. */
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

    /** Posts something else until the gate is busy, so that the next post waits. */
    fun fill() {
        repeat(MANY) { if (synchronized(works) { works.isEmpty() }) gate.enter(Other) }
        check(synchronized(works) { works.isNotEmpty() }) { "the gate lets everything through" }
        run()
    }

    private companion object {
        /** More than can pass at once in any test. */
        const val MANY = 40
    }

    private object Other : GatedPost {
        override fun isMoot() = false
        override fun post(waitedMs: Long) = true
        override fun ended() = Unit
    }

    /** Runs the gate's threads until nothing waits. */
    fun run() {
        while (true) (synchronized(works) { works.removeFirstOrNull() } ?: return)()
    }
}
