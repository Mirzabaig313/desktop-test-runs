package dev.framebind.host.plugin

import java.util.concurrent.Executor
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * [PluginHost.permissionState] and [PluginHost.requestPermissionState] through the bridge, on a
 * scripted platform: the declared set, the grants and the rationale each read are the script's,
 * and the refusal record is [FakeRefusalRecord]. The main thread is a direct executor, so a
 * request runs on the thread that makes it; the test answers a dialog with
 * [PluginBridge.onPermissionResult].
 */
class PluginBridgePermissionTest {
    private val direct = Executor { it.run() }
    private val native = FakeNative()
    private val platform = FakePlatform().apply { declared = setOf(CAMERA, MICROPHONE) }
    private val record = FakeRefusalRecord()
    private val plugin = TestPlugin("framebind.permission", native.log)
    private val states = LinkedBlockingQueue<Int>()
    private val bridges = ArrayList<PluginBridge>()

    @After
    fun tearDown() {
        for (bridge in bridges) bridge.shutdown()
    }

    /** A bridge over [platform] and [record]; [plugin]'s host is its own. */
    private fun start(): PluginBridge {
        val bridge = PluginBridge.start(
            listOf(plugin), direct, null, platform, refusals = record,
        ) { FakeNative() }!!
        bridges += bridge
        return bridge
    }

    private fun host(): PluginHost = plugin.host!!

    /** Asks for [permission] and returns the request code the platform was given. */
    private fun ask(permission: String): Int {
        host().requestPermissionState(permission) { states += it }
        val (asked, code) = platform.permissionRequests.poll(5, TimeUnit.SECONDS)
            ?: error("no dialog was asked")
        assertEquals(permission, asked)
        return code
    }

    /** One request refused with the rationale reading [before] and then [after]. */
    private fun refuse(bridge: PluginBridge, before: Boolean, after: Boolean): Int {
        platform.rationale[CAMERA] = before
        val code = ask(CAMERA)
        platform.rationale[CAMERA] = after
        assertTrue(bridge.onPermissionResult(code, false))
        return states.poll(5, TimeUnit.SECONDS) ?: error("no state")
    }

    @Test
    fun anUndeclaredPermissionIsNotDeclaredWithoutAsking() {
        start()
        host().requestPermissionState(CONTACTS) { states += it }
        assertEquals(listOf(PermissionState.NOT_DECLARED), states.toList())
        assertEquals(PermissionState.NOT_DECLARED, host().permissionState(CONTACTS))
        assertTrue("no dialog", platform.permissionRequests.isEmpty())
        assertEquals("read once, at start", 1, platform.declaredReads.get())
    }

    @Test
    fun aGrantedPermissionAnswersAtOnce() {
        start()
        platform.granted += CAMERA
        host().requestPermissionState(CAMERA) { states += it }
        assertEquals(listOf(PermissionState.GRANTED), states.toList())
        assertEquals(PermissionState.GRANTED, host().permissionState(CAMERA))
        assertTrue("no dialog", platform.permissionRequests.isEmpty())
    }

    @Test
    fun aGrantWithNothingRecordedWritesNothing() {
        val bridge = start()
        platform.granted += CAMERA
        host().requestPermissionState(CAMERA) { states += it }
        platform.granted -= CAMERA
        val code = ask(CAMERA)
        assertTrue(bridge.onPermissionResult(code, true))
        assertEquals(listOf(PermissionState.GRANTED, PermissionState.GRANTED), states.toList())
        assertEquals("no preferences write", 0, record.writes.get())
    }

    @Test
    fun aRefusalAlreadyRecordedWritesNothing() {
        val bridge = start()
        refuse(bridge, before = false, after = true)
        refuse(bridge, before = true, after = false)
        assertEquals("one write, for the first refusal", 1, record.writes.get())
    }

    @Test
    fun aFailingRecordStillAnswers() {
        val bridge = start()
        record.addThrows = true
        assertEquals(PermissionState.DENIED, refuse(bridge, before = false, after = true))
    }

    @Test
    fun aGrantAfterTheDialogIsGranted() {
        val bridge = start()
        val code = ask(CAMERA)
        assertTrue(bridge.onPermissionResult(code, true))
        assertEquals(listOf(PermissionState.GRANTED), states.toList())
    }

    @Test
    fun aFirstRefusalIsDenied() {
        val bridge = start()
        assertEquals(PermissionState.DENIED, refuse(bridge, before = false, after = true))
        assertEquals(setOf(CAMERA), record.names)
    }

    @Test
    fun aSecondRefusalIsBlocked() {
        val bridge = start()
        assertEquals(PermissionState.DENIED, refuse(bridge, before = false, after = true))
        assertEquals(PermissionState.BLOCKED, refuse(bridge, before = true, after = false))
    }

    @Test
    fun aSecondRefusalIsBlockedWithNoRecord() {
        val bridge = start()
        assertEquals(PermissionState.BLOCKED, refuse(bridge, before = true, after = false))
    }

    @Test
    fun aDismissedFirstAskIsDenied() {
        val bridge = start()
        assertEquals(PermissionState.DENIED, refuse(bridge, before = false, after = false))
    }

    @Test
    fun twoDismissedAsksAreDeniedThenBlocked() {
        // Every refusal is recorded, a dismissal too: the second reads BLOCKED through the
        // record. The price of reading a permission blocked in the settings as BLOCKED at its
        // second request (the limit in `requestPermissionState`'s KDoc).
        val bridge = start()
        assertEquals(PermissionState.DENIED, refuse(bridge, before = false, after = false))
        assertEquals(PermissionState.BLOCKED, refuse(bridge, before = false, after = false))
    }

    @Test
    fun anInterruptedRequestIsDenied() {
        // Refused once before (the rationale reads true), then a request whose results come
        // back empty: `HostActivity` passes it on as not granted, and the rationale stays true.
        val bridge = start()
        assertEquals(PermissionState.DENIED, refuse(bridge, before = true, after = true))
    }

    @Test
    fun aRefusalRecordedBeforeARestartIsBlocked() {
        val first = start()
        refuse(first, before = false, after = true)
        assertEquals(PermissionState.BLOCKED, refuse(first, before = true, after = false))
        first.shutdown()
        // A new activity: a new bridge over the same record. Blocked, the system shows no
        // dialog and the rationale reads false before and after.
        val second = start()
        assertEquals(PermissionState.BLOCKED, refuse(second, before = false, after = false))
    }

    @Test
    fun aGrantClearsTheRecord() {
        val bridge = start()
        refuse(bridge, before = false, after = true)
        val code = ask(CAMERA)
        assertTrue(bridge.onPermissionResult(code, true))
        assertEquals(PermissionState.GRANTED, states.poll(5, TimeUnit.SECONDS))
        assertEquals(emptySet<String>(), record.names)
        // Revoked later in the settings, then a dialog dismissed: not blocked.
        assertEquals(PermissionState.DENIED, refuse(bridge, before = false, after = false))
    }

    @Test
    fun theRecordHoldsNamesOnly() {
        val bridge = start()
        refuse(bridge, before = false, after = true)
        val code = ask(MICROPHONE)
        assertTrue(bridge.onPermissionResult(code, true))
        host().requestPermissionState(CONTACTS) {}
        host().permissionState(MICROPHONE)
        // The refused permission's name, nothing for a grant, a check or an undeclared one.
        assertEquals(setOf(CAMERA), record.names)
    }

    @Test
    fun aCheckNeverAnswersBlocked() {
        val bridge = start()
        refuse(bridge, before = false, after = true)
        assertEquals(PermissionState.BLOCKED, refuse(bridge, before = true, after = false))
        assertEquals(PermissionState.DENIED, host().permissionState(CAMERA))
    }

    @Test
    fun noResultAfterDetach() {
        val bridge = start()
        val code = ask(CAMERA)
        bridge.shutdown()
        assertTrue(bridge.onPermissionResult(code, false))
        host().requestPermissionState(CAMERA) { states += it }
        assertTrue(states.isEmpty())
        assertTrue("no new dialog", platform.permissionRequests.isEmpty())
        assertTrue("nothing recorded", record.names.isEmpty())
    }

    @Test(timeout = 60_000)
    fun allCodesPendingAnswersDeniedAtOnce() {
        start()
        repeat(PluginBridge.MAX_PENDING_REQUESTS) { host().requestPermission("p") {} }
        platform.permissionRequests.clear()
        platform.rationale[CAMERA] = true
        host().requestPermissionState(CAMERA) { states += it }
        assertEquals(listOf(PermissionState.DENIED), states.toList())
        assertTrue("no dialog", platform.permissionRequests.isEmpty())
        assertTrue("nothing recorded", record.names.isEmpty())
    }

    private companion object {
        const val CAMERA = "android.permission.CAMERA"
        const val MICROPHONE = "android.permission.RECORD_AUDIO"
        const val CONTACTS = "android.permission.READ_CONTACTS"
    }
}
