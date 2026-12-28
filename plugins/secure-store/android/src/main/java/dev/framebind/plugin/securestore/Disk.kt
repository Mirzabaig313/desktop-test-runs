package dev.framebind.plugin.securestore

import java.io.Closeable
import java.io.IOException
import java.nio.ByteBuffer
import java.nio.channels.FileChannel
import java.nio.file.FileAlreadyExistsException
import java.nio.file.Files
import java.nio.file.LinkOption
import java.nio.file.NoSuchFileException
import java.nio.file.Path
import java.nio.file.StandardCopyOption
import java.nio.file.StandardOpenOption
import java.nio.file.attribute.BasicFileAttributes

/**
 * The file system calls the store makes, one step each. A killed process has done the steps before
 * and none after.
 */
internal interface Disk {
    /** False is certain: a doubt throws. */
    @Throws(IOException::class)
    fun isThere(path: Path): Boolean

    @Throws(IOException::class)
    fun makeFolder(path: Path)

    /** Waits for the lock. */
    @Throws(IOException::class)
    fun lock(path: Path): Closeable

    @Throws(IOException::class)
    fun names(path: Path): List<String>

    /** At most [max] bytes. */
    @Throws(IOException::class)
    fun read(path: Path, max: Int): ByteArray

    @Throws(IOException::class)
    fun create(path: Path): NewFile

    /** Atomic, replacing [to]. */
    @Throws(IOException::class)
    fun rename(from: Path, to: Path)

    @Throws(IOException::class)
    fun delete(path: Path): Boolean

    /** Waits until the folder's names are durable. */
    @Throws(IOException::class)
    fun syncFolder(path: Path)
}

internal interface NewFile : Closeable {
    @Throws(IOException::class)
    fun write(bytes: ByteArray)

    /** Waits until the bytes survive a power cut. */
    @Throws(IOException::class)
    fun keep()
}

/** On `java.nio.file`, since `java.io.File` answers false for every failure. */
internal object FileDisk : Disk {
    override fun isThere(path: Path): Boolean = try {
        Files.readAttributes(path, BasicFileAttributes::class.java, LinkOption.NOFOLLOW_LINKS)
        true
    } catch (e: NoSuchFileException) {
        false
    }

    override fun makeFolder(path: Path) {
        try {
            Files.createDirectory(path)
        } catch (e: FileAlreadyExistsException) {
            // Made earlier, or by another process.
        }
    }

    override fun lock(path: Path): Closeable {
        val channel = FileChannel.open(path, StandardOpenOption.CREATE, StandardOpenOption.WRITE)
        try {
            channel.lock()
        } catch (e: Throwable) {
            channel.close()
            throw e
        }
        // The lock ends with its channel or the process.
        return channel
    }

    override fun names(path: Path): List<String> =
        Files.newDirectoryStream(path).use { entries -> entries.map { it.fileName.toString() } }

    override fun read(path: Path, max: Int): ByteArray =
        FileChannel.open(path, StandardOpenOption.READ).use { file ->
            val buffer = ByteBuffer.allocate(max)
            while (buffer.hasRemaining()) {
                if (file.read(buffer) < 0) break
            }
            buffer.array().copyOf(buffer.position())
        }

    override fun create(path: Path): NewFile {
        val options = arrayOf(StandardOpenOption.CREATE_NEW, StandardOpenOption.WRITE)
        val file = FileChannel.open(path, *options)
        return object : NewFile, Closeable by file {
            override fun write(bytes: ByteArray) {
                val buffer = ByteBuffer.wrap(bytes)
                while (buffer.hasRemaining()) file.write(buffer)
            }

            override fun keep() = file.force(true)
        }
    }

    override fun rename(from: Path, to: Path) {
        Files.move(from, to, StandardCopyOption.ATOMIC_MOVE)
    }

    override fun delete(path: Path): Boolean = Files.deleteIfExists(path)

    override fun syncFolder(path: Path) =
        FileChannel.open(path, StandardOpenOption.READ).use { it.force(true) }
}
