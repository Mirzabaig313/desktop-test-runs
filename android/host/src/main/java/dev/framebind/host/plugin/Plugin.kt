package dev.framebind.host.plugin

/**
 * The native half of a plugin channel; its Rust half wraps the same channel in a typed API. An
 * app lists its plugins in [dev.framebind.host.HostActivity.plugins].
 *
 * Threads: [onAttach], [onUnrun], [onDetach] and [onForeground] run on the main thread. [onCall],
 * [onCancel], [onListen] and [onUnlisten] run on the main thread, in arrival order, when
 * [runsOnMain] is true. Otherwise [onCall] runs on this plugin's own threads: each background
 * plugin has threads of its own, at most [concurrency] at once, so one that blocks in [onCall]
 * holds back no other plugin. With [concurrency] 1 its calls run one at a time in arrival order;
 * a call that blocks still holds back this plugin's later calls, so hand long work to a thread of
 * your own and reply from there. A background plugin's [onCancel], [onListen] and [onUnlisten]
 * run on the bridge's one `plugin-control` thread, shared by every background plugin, in arrival
 * order and possibly while [onCall] runs: they are not ordered with this plugin's calls, and
 * they must return promptly (slow work goes to the plugin's own threads). So a call Rust sent
 * after a listen may reach [onCall] before [onListen] has run, and an [PluginHost.emit] made
 * there is then dropped. [onListen] and [onUnlisten] come in pairs, in that order, until the
 * activity is destroyed: at shutdown a Listen that ran may get no Unlisten (a queued one is
 * skipped, and Rust sends none after it closes), so release in [onDetach] whatever [onListen]
 * took. A Listen after a Listen, or an Unlisten with no Listen before it, never reaches a
 * plugin. A main-thread plugin gets every other Listen and Unlisten. For a background plugin,
 * a Listen that has not started when its Unlisten arrives is dropped with it, so a quick
 * subscribe then unsubscribe from Rust reaches it as a pair or not at all; an unsubscribe then
 * a subscribe always reaches it as both.
 *
 * A hook that throws is ignored, except [onCall]: its call is then answered with a plugin error
 * (code -1, the exception's class name as the message; nothing else of the exception leaves).
 * The bridge never logs, and a plugin should not log a payload either.
 */
interface Plugin {
    /** The channel name; the Rust side's `Channel` has the same name. */
    val channel: String

    /** True: calls run on the main thread. False: on this plugin's threads (see [concurrency]). */
    val runsOnMain: Boolean get() = true

    /**
     * How many of this plugin's calls may run at once when [runsOnMain] is false; read once, at
     * start-up. Calls past it wait in arrival order, up to 1,024 waiting (`MAX_QUEUED_CALLS`)
     * holding up to 16 MiB of payload between them (`MAX_QUEUED_BYTES`; a lone waiting call may
     * hold more, up to [maxMessage]); a call past either is answered "busy" without reaching
     * [onCall]. A main-thread plugin's calls posted to the main thread and not started have the
     * same two bounds. Threads are made only
     * as calls arrive. At 1 the plugin's one thread stays, parked, until the activity is
     * destroyed, because a thread that retired when idle could let a later call overtake an
     * earlier one; above 1 no order is promised, so idle threads end after 30 s. Ignored for a
     * main-thread plugin, though a value below 1 still fails start-up.
     */
    val concurrency: Int get() = 1

    /**
     * The largest payload this channel takes, in bytes; read once, at start-up. Must equal the
     * Rust `Channel`'s `max_message` (1 MiB, `1 << 20`, unless the channel raises it): both
     * sides refuse what is over it. Here a call over it is answered "too large" without
     * reaching [onCall], a reply over it is not sent (the call is answered "too large"
     * instead), and an event over it is dropped. A negative value fails start-up.
     */
    val maxMessage: Int get() = 1 shl 20

    /**
     * Whether the channel carries secrets; read once, at start-up. It has no default, so every
     * plugin says it. True for a password, a key, a token, or a user's own text or files; the
     * Rust half then makes its channel with `Channel::secret`, and with `Channel::plain` when
     * this is false. The two must match: a call from a Rust half that says the other is
     * answered "bad message", its payload zero-filled, and never reaches [onCall]. A Rust half
     * that only listens sends no flag, so a mismatch there is not seen.
     *
     * When true, the bridge zero-fills each call's payload and reply once it is handed on. An
     * array given to [PluginHost.emit] is zero-filled whatever this says.
     */
    val sensitive: Boolean

    /**
     * Before any other hook: keep [host] to emit events or reach the activity. Calls may arrive
     * as soon as every plugin is attached.
     */
    fun onAttach(host: PluginHost) {}

    /**
     * After the host closed and before [onDetach]: [call] waited for a thread and never runs. The
     * bridge hands over each such call of the plugin once, in the order they came, so at most as
     * many as its queue holds. By default it is dropped, and so is what the app asked for.
     *
     * A plugin that has to do something all the same, as one that takes text off the screen, notes
     * it here and does it in [onDetach]. It returns at once: this runs on the main thread. The app
     * has its answer ("host gone"), so a reply answers nothing. The payload is zero-filled as this
     * returns, whether or not it threw and whatever [sensitive] says; a throw is ignored. A call
     * that Rust cancelled while it waited is not handed over.
     *
     * Its Rust twin is `PlatformHalf::unrun` (`framebind_core::plugin::PlatformHalf`).
     */
    fun onUnrun(call: PluginCall) {}

    /**
     * Last hook, as the activity is destroyed. Calls still pending are answered "host gone" by
     * Rust; replies and events from now on are dropped. Stop any work of your own here.
     *
     * The bridge first lets a background [onCall] that is still running end, within a shared
     * 2 s budget for the whole shutdown. A call that runs past it is left running, and this
     * hook runs all the same, possibly while that [onCall] is still on this plugin's threads;
     * the bridge does not interrupt it, and a sensitive payload it holds is wiped only once it
     * returns. A hook ([onCancel], [onListen], [onUnlisten]) or a [PluginHost.schedule] block
     * stuck on `plugin-control` past the budget is left running in the same way.
     */
    fun onDetach() {}

    /** The activity is started (true) or stopped (false). */
    fun onForeground(foreground: Boolean) {}

    /** One call from Rust; answer it once, now or later, from any thread (see [PluginCall]). */
    fun onCall(call: PluginCall)

    /**
     * Rust dropped interest in call [callId]: stop its work if you can. A reply is discarded.
     * For a background plugin it runs on `plugin-control` (see the class doc). The call is
     * already [PluginCall.isCancelled] when this runs. It may run before [onCall]
     * started (the call then never reaches [onCall]) or while [onCall] runs; the payload stays
     * intact until [onCall] returns. [callId] may name a call this plugin never saw or has
     * answered already: ignore those. Work kept per call for this hook to stop: register it,
     * then check [PluginCall.isCancelled], and stop at once if it is true; the registry must be
     * thread-safe, since this hook and [onCall] run on different threads.
     */
    fun onCancel(callId: Long) {}

    /** Rust has its first event listener: [PluginHost.emit] goes through from now on. */
    fun onListen() {}

    /** Rust's last listener left: [PluginHost.emit] is dropped from now on. */
    fun onUnlisten() {}
}
