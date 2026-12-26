package dev.framebind.gradle;

import java.io.ByteArrayOutputStream;
import java.io.Closeable;
import java.io.IOException;
import java.io.InputStream;
import java.nio.ByteBuffer;
import java.nio.charset.CharacterCodingException;
import java.nio.charset.StandardCharsets;
import java.time.Duration;
import java.util.List;
import java.util.concurrent.TimeUnit;

/**
 * Waits for a tool the plugin started ({@code cargo}, {@code llvm-nm}, {@code llvm-readelf})
 * while it reads the tool's output into memory, so neither the disk nor the heap holds more than
 * a stated bound. The output past {@link Limits#maxOutputBytes} stops the tool at once; the error
 * output keeps its first {@link Limits#maxErrorBytes} and drops the rest while the tool runs on;
 * the time past {@link Limits#timeout} stops the tool. Each stopped tool is killed and waited for.
 *
 * <p>The reads run on the calling thread and never block: each step reads only what a stream
 * holds, so a tool's child that keeps a stream open after the tool exits holds no thread. The
 * caller starts the process (its command, folder and environment) and turns each ending into its
 * own failure message.
 */
final class BoundedProcess {
    /** The most bytes one step reads from a stream; the output passes its cap by at most this. */
    static final int READ_BUFFER_BYTES = 8 * 1024;

    /**
     * The error output a run keeps: its start is all a failure quotes or searches, so a tool that
     * prints more costs no more memory.
     */
    static final int MAX_ERROR_BYTES = 64 * 1024;

    /** The most of a stream a capture reserves before the tool prints anything. */
    private static final int INITIAL_CAPTURE_BYTES = 64 * 1024;

    /**
     * The largest cap: a JVM array holds a little less than {@code Integer.MAX_VALUE} elements,
     * and each stream's bytes are kept in one.
     */
    static final long MAX_CAP_BYTES = Integer.MAX_VALUE - 8;

    /** How long a step waits for the tool when neither stream held anything. */
    private static final long IDLE_WAIT_MS = 10;

    private BoundedProcess() {}

    /**
     * The bounds of one run.
     *
     * @param timeout how long the tool may run
     * @param maxOutputBytes the most output read; more stops the tool
     * @param maxErrorBytes the most error output kept; the rest is read and dropped
     */
    record Limits(Duration timeout, long maxOutputBytes, long maxErrorBytes) {
        Limits {
            // Each stream's bytes are kept in one byte array (MAX_CAP_BYTES).
            if (maxOutputBytes < 0
                    || maxErrorBytes < 0
                    || maxOutputBytes > MAX_CAP_BYTES
                    || maxErrorBytes > MAX_CAP_BYTES) {
                throw new IllegalArgumentException("a byte limit is out of range");
            }
        }
    }

    /** How a run ended. */
    enum Ending {
        /** The tool exited by itself; {@link Result#exitCode} holds its code. */
        EXITED,
        /** The tool ran past {@link Limits#timeout} and was killed. */
        TIMED_OUT,
        /** The tool printed more than {@link Limits#maxOutputBytes} and was killed. */
        OUTPUT_PAST_CAP
    }

    /**
     * What a run produced.
     *
     * @param ending how it ended
     * @param exitCode the tool's exit code when it {@link Ending#EXITED}, else -1
     * @param output the output read, at most {@link Limits#maxOutputBytes}
     * @param errorStart the start of the error output, at most {@link Limits#maxErrorBytes}
     * @param errorCut whether the error output was longer than {@code errorStart}
     */
    record Result(
            Ending ending, int exitCode, byte[] output, byte[] errorStart, boolean errorCut) {}

    /**
     * Closes the tool's input at once, then reads its output and error output until it exits,
     * prints past the cap or runs past the time limit. A tool that reads its input sees its end
     * and cannot wait for it until the time limit.
     *
     * @param process a started tool whose input, output and error output are pipes
     * @param limits the bounds
     * @return what it produced
     * @throws IOException when a stream cannot be read; the tool and its children are then killed
     * @throws InterruptedException when the wait is interrupted; the tool and its children are
     *     then killed
     */
    static Result run(Process process, Limits limits) throws IOException, InterruptedException {
        long deadline = System.nanoTime() + limits.timeout().toNanos();
        Capture output = new Capture(process.getInputStream(), limits.maxOutputBytes());
        Capture error = new Capture(process.getErrorStream(), limits.maxErrorBytes());
        boolean finished = false;
        Throwable pending = null;
        try {
            process.getOutputStream().close();
            while (true) {
                boolean exited = !process.isAlive();
                // After the exit, one more pass takes what the tool wrote before it ended.
                boolean read = output.step() | error.step();
                if (output.passedTheCap()) {
                    return stopped(process, Ending.OUTPUT_PAST_CAP, output, error);
                }
                if (exited && !read) {
                    finished = true;
                    return new Result(
                            Ending.EXITED,
                            process.exitValue(),
                            output.bytes(),
                            error.bytes(),
                            error.cut());
                }
                long left = deadline - System.nanoTime();
                if (left <= 0) {
                    return stopped(process, Ending.TIMED_OUT, output, error);
                }
                if (!read) {
                    process.waitFor(
                            Math.min(left, TimeUnit.MILLISECONDS.toNanos(IDLE_WAIT_MS)),
                            TimeUnit.NANOSECONDS);
                }
            }
        } catch (Throwable t) {
            pending = t;
            throw t;
        } finally {
            if (!finished && process.isAlive()) {
                Executables.killTree(process);
            }
            IOException closeFailure = closeStreams(process);
            // A failed close keeps the run's own result or failure: the pipes are freed with the
            // process anyway, and the run already has all it reads.
            if (closeFailure != null && pending != null) {
                pending.addSuppressed(closeFailure);
            }
        }
    }

    /**
     * Frees the pipes now rather than when the process object is collected.
     *
     * @return the first failure to close one, or null; every pipe is tried
     */
    private static IOException closeStreams(Process process) {
        IOException first = null;
        for (Closeable stream :
                List.of(
                        process.getOutputStream(),
                        process.getInputStream(),
                        process.getErrorStream())) {
            try {
                stream.close();
            } catch (IOException e) {
                if (first == null) {
                    first = e;
                } else {
                    first.addSuppressed(e);
                }
            }
        }
        return first;
    }

    /**
     * {@code bytes} decoded as UTF-8, refusing any byte sequence that is not UTF-8.
     *
     * @param bytes the bytes
     * @return the text
     * @throws CharacterCodingException when the bytes are not UTF-8
     */
    static String utf8(byte[] bytes) throws CharacterCodingException {
        return StandardCharsets.UTF_8.newDecoder().decode(ByteBuffer.wrap(bytes)).toString();
    }

    private static Result stopped(Process process, Ending ending, Capture output, Capture error)
            throws InterruptedException {
        Executables.killAndWait(process);
        return new Result(ending, -1, output.bytes(), error.bytes(), error.cut());
    }

    /** One stream read without blocking: the bytes up to a cap, and a count of the rest. */
    private static final class Capture {
        private final InputStream in;
        private final long cap;
        private final ByteArrayOutputStream kept;
        private final byte[] buffer = new byte[READ_BUFFER_BYTES];
        private long total;

        Capture(InputStream in, long cap) {
            this.in = in;
            this.cap = cap;
            this.kept = new ByteArrayOutputStream((int) Math.min(cap, INITIAL_CAPTURE_BYTES));
        }

        /** Reads what the stream holds now, up to one buffer; whether it read anything. */
        boolean step() throws IOException {
            int ready = in.available();
            if (ready <= 0) {
                return false;
            }
            int count = in.read(buffer, 0, Math.min(ready, buffer.length));
            if (count <= 0) {
                return false;
            }
            int keep = (int) Math.max(0, Math.min(count, cap - kept.size()));
            kept.write(buffer, 0, keep);
            total += count;
            return true;
        }

        boolean passedTheCap() {
            return total > cap;
        }

        boolean cut() {
            return total > kept.size();
        }

        byte[] bytes() {
            return kept.toByteArray();
        }
    }
}
