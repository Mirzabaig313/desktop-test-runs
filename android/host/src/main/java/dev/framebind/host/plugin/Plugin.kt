package dev.framebind.host.plugin

/**
 * The native half of a plugin channel. The Rust half wraps the same channel in a typed API. An app
 * lists its plugins in [dev.framebind.host.HostActivity.plugins].
 *
 * Threads: [onAttach], [onUnrun], [onDetach] and [onForeground] run on the main thread. When
 * [runsOnMain] is true, so do [onCall], [onCancel], [onListen] and [onUnlisten], in the order they
 * arrive.
 *
 * Otherwise [onCall] runs on threads that belong to this plugin, at most [concurrency] at once, so
 * a call that blocks holds back no other plugin. [onCancel], [onListen] and [onUnlisten] then run
 * on one `plugin-control` thread that all background plugins share. They must return quickly, and
 * may run while [onCall] does or before an earlier call has started.
 *
 * [onListen] and [onUnlisten] alternate, starting with [onListen]. A background plugin may see
 * neither when Rust subscribes and unsubscribes quickly. When the activity is destroyed an
 * [onListen] may get no [onUnlisten], so release in [onDetach] what it took.
 *
 * A hook that throws is ignored. When [onCall] throws, its call is answered with a plugin error:
 * code -1 and the exception's class name. Do not log a payload.
 */
interface Plugin {
    /** The channel's name, the same as in Rust's `Channel`. */
    val channel: String

    /** True runs calls on the main thread, false on this plugin's own threads. */
    val runsOnMain: Boolean get() = true

    /**
     * How many calls may run at once when [runsOnMain] is false. Read once, at the start of the
     * activity, which fails for a value below 1. With 1, calls run one at a time in the order they
     * arrive. Above 1 no order is promised.
     *
     * At most 1,024 calls with 16 MiB of payload wait for a thread. A call past that is answered
     * "busy" and does not reach [onCall]. The same limits hold for the waiting calls of a
     * main-thread plugin.
     */
    val concurrency: Int get() = 1

    /**
     * The largest payload in bytes, for calls, replies and events. Read once, at the start of the
     * activity. Must equal `max_message` of Rust's `Channel`, which is 1 MiB by default.
     *
     * A call or a reply over it is answered "too large", and an event over it is dropped.
     */
    val maxMessage: Int get() = 1 shl 20

    /**
     * Whether the channel carries secrets: a password, a key, a token, or a user's own text or
     * files. The Rust half then makes its channel with `Channel::secret`, and otherwise with
     * `Channel::plain`. When the two differ every call is answered "bad message".
     *
     * When true, the payload of each call and its reply are overwritten with zeros after use.
     * Arrays given to [PluginHost.emit] always are. Read once, at the start of the activity.
     */
    val sensitive: Boolean

    /** Runs first. Keep [host] to emit events and reach the activity. */
    fun onAttach(host: PluginHost) {}

    /**
     * A call that waited for a thread when the activity was destroyed and never runs. Runs before
     * [onDetach], once for each such call and in their order. A call that Rust cancelled is left
     * out.
     *
     * Override it when the call must not be lost, as one that takes text off the screen: note it
     * here and do the work in [onDetach]. Return at once. The app already has the answer "host
     * gone", so a reply does nothing, and the payload is overwritten when this returns.
     */
    fun onUnrun(call: PluginCall) {}

    /**
     * Runs last, as the activity is destroyed. Stop your own work here. Replies and events are
     * dropped from now on.
     *
     * All plugins together get 2 s for the calls and hooks that still run. After that this runs
     * anyway, possibly while [onCall] does. A sensitive payload is then overwritten only once
     * [onCall] returns.
     */
    fun onDetach() {}

    /** The activity was started (true) or stopped (false). */
    fun onForeground(foreground: Boolean) {}

    /** A call from Rust. Answer it once, now or later, from any thread. */
    fun onCall(call: PluginCall)

    /**
     * Rust no longer wants the answer to [callId]. Stop its work if you can. The call may be one
     * that this plugin has answered or has never seen, and it may still be running in [onCall].
     *
     * [PluginCall.isCancelled] is already true. To stop work from here, register it in a
     * thread-safe map in [onCall] and then check [PluginCall.isCancelled], since this hook may have
     * run before.
     */
    fun onCancel(callId: Long) {}

    /** Rust has a listener. [PluginHost.emit] works from now on. */
    fun onListen() {}

    /** Rust's last listener has gone. [PluginHost.emit] drops events from now on. */
    fun onUnlisten() {}
}
