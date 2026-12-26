package dev.framebind.plugin.filepicker

import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.CancellationSignal
import android.os.OperationCanceledException
import android.os.ParcelFileDescriptor
import android.os.Process
import android.provider.OpenableColumns
import java.io.FileInputStream
import java.io.FileNotFoundException
import java.io.IOException
import java.io.InputStream
import java.util.concurrent.atomic.AtomicReference

/**
 * Where the plugin meets the platform: the picker's `Intent`, the URI in its result, the
 * provider behind an authority and the document's read, as plain facts. The phone's is
 * [AndroidDocumentSource]; the JVM tests use a fake. Every decision on these facts (the scheme,
 * the provider's uid, the cap, the name and the type) is the plugin's, not this seam's.
 */
internal interface DocumentSource {
    /** The app's own uid: a provider of this uid is refused. */
    val appUid: Int

    /** Any thread. The intent that shows the system's document picker as [request] says. */
    fun intentFor(request: OpenDocumentRequest): Intent

    /** Main thread. The document an activity result's [data] names; null when it holds none. */
    fun documentOf(data: Intent?): PickedDocument?

    /**
     * The plugin's read thread. The uid of the app whose content provider serves [authority],
     * or null when no provider resolves.
     */
    fun providerUid(authority: String): Int?
}

/** A picked document's URI: its scheme and authority, and a read of it. */
internal interface PickedDocument {
    /** The URI's scheme, as the platform gives it (no case change). */
    val scheme: String?

    /** The URI's authority, decoded; null when it has none. */
    val authority: String?

    /**
     * The plugin's read thread. A read of the document; nothing is opened until
     * [DocumentRead.open].
     */
    fun newRead(): DocumentRead
}

/**
 * One read of a picked document. [cancel] may run on any thread at any time, from before
 * [open] to after [close]; the other members run on the plugin's read thread, in the order
 * [open], [displayName], [mimeType], [stream], then [close].
 */
internal interface DocumentRead {
    /**
     * Opens the document for reading and returns its size as the provider reports it, or -1
     * when it does not know (a pipe). Blocks while the provider opens it.
     *
     * @throws IOException or a `RuntimeException` (a refused access, a provider's own failure,
     * the open cancelled) when it cannot be opened.
     */
    fun open(): Long

    /** The display name, or null when the provider gives none or fails to. */
    fun displayName(): String?

    /** The type as the provider gives it, or null when it gives none or fails to. */
    fun mimeType(): String?

    /** The opened document's bytes. The caller never closes it: [close] does. */
    fun stream(): InputStream

    /**
     * Any thread. Cancels an open in progress and closes the descriptor, to end a read blocked
     * on it; on the phone that the close ends a blocked read is unverified.
     */
    fun cancel()

    /** Closes the descriptor, once; later calls do nothing. */
    fun close()
}

/**
 * The phone's platform. [context] is the application's, read on the main thread in `onAttach`:
 * its `ContentResolver` and `PackageManager` are safe on any thread, the activity is not.
 */
internal class AndroidDocumentSource(context: Context) : DocumentSource {
    private val resolver: ContentResolver = context.contentResolver
    private val packages: PackageManager = context.packageManager

    override val appUid: Int = Process.myUid()

    override fun intentFor(request: OpenDocumentRequest): Intent {
        val intent = Intent(request.action).addCategory(request.category).setType(request.type)
        request.mimeTypes?.let { intent.putExtra(Intent.EXTRA_MIME_TYPES, it.toTypedArray()) }
        return intent
    }

    override fun documentOf(data: Intent?): PickedDocument? =
        data?.data?.let { AndroidPickedDocument(resolver, it) }

    override fun providerUid(authority: String): Int? {
        val info = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            packages.resolveContentProvider(authority, PackageManager.ComponentInfoFlags.of(0))
        } else {
            // The flags form above exists from API 33; this is its form before.
            @Suppress("DEPRECATION")
            packages.resolveContentProvider(authority, 0)
        }
        return info?.applicationInfo?.uid
    }
}

private class AndroidPickedDocument(
    private val resolver: ContentResolver,
    private val uri: Uri,
) : PickedDocument {
    override val scheme: String? = uri.scheme
    override val authority: String? = uri.authority

    override fun newRead(): DocumentRead = AndroidDocumentRead(resolver, uri)
}

/**
 * A read through `ContentResolver.openFileDescriptor(uri, "r", signal)`. [cancel] cancels the
 * signal, which ends an open in progress, and closes the descriptor, whose `FileDescriptor` the
 * stream shares, to end a read blocked on it, as the host's clipboard read does. That the close
 * wakes a blocked read is not checked by any test here: the JVM tests use a fake read.
 */
private class AndroidDocumentRead(
    private val resolver: ContentResolver,
    private val uri: Uri,
) : DocumentRead {
    private val signal = CancellationSignal()
    private val descriptor = AtomicReference<ParcelFileDescriptor?>(null)

    override fun open(): Long {
        val opened = resolver.openFileDescriptor(uri, "r", signal)
            ?: throw FileNotFoundException("no descriptor")
        descriptor.set(opened)
        // Cancelled while the provider opened it: that cancel found no descriptor to close.
        if (signal.isCanceled) {
            close()
            throw OperationCanceledException()
        }
        return opened.statSize
    }

    override fun displayName(): String? = try {
        resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null, signal)
            ?.use { cursor ->
                val column = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                if (column >= 0 && cursor.moveToFirst() && !cursor.isNull(column)) {
                    cursor.getString(column)
                } else {
                    null
                }
            }
    } catch (e: RuntimeException) {
        // A provider that cannot answer the query: the name is optional, the file is not.
        null
    }

    override fun mimeType(): String? = try {
        resolver.getType(uri)
    } catch (e: RuntimeException) {
        // As for the name: the reply then carries application/octet-stream.
        null
    }

    override fun stream(): InputStream {
        val opened = descriptor.get() ?: throw IOException("closed")
        // Shares the descriptor's FileDescriptor, so closing the descriptor closes this too.
        return FileInputStream(opened.fileDescriptor)
    }

    override fun cancel() {
        signal.cancel()
        close()
    }

    override fun close() {
        try {
            descriptor.getAndSet(null)?.close()
        } catch (e: IOException) {
            // Already closed, or the provider is gone: nothing left to release.
        }
    }
}
