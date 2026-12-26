package dev.framebind.gradle;

import static org.junit.Assert.assertArrayEquals;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertThrows;
import static org.junit.Assert.assertTrue;

import java.io.ByteArrayInputStream;
import java.io.File;
import java.io.FilterInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.charset.CharacterCodingException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.time.Duration;
import java.util.List;
import java.util.Optional;
import java.util.concurrent.TimeUnit;
import org.junit.Rule;
import org.junit.Test;
import org.junit.rules.TemporaryFolder;

/**
 * A tool run with its output read while it runs: the output capped, the error output's start
 * kept, the time bounded, and the tool ended in each case. Shell scripts stand in for the tools.
 */
public class BoundedProcessTest {
    /** The fake tools. */
    @Rule public final TemporaryFolder folder = new TemporaryFolder();

    /** Longer than any case takes unless the tool is left to run to its end. */
    private static final Duration LONG = Duration.ofSeconds(30);

    @Test
    public void theOutputTheErrorOutputAndTheExitCodeAreReturned() throws Exception {
        BoundedProcess.Result result =
                run(
                        "printf out; printf err >&2; exit 3",
                        new BoundedProcess.Limits(LONG, 100, 100));
        assertEquals(BoundedProcess.Ending.EXITED, result.ending());
        assertEquals(3, result.exitCode());
        assertArrayEquals("out".getBytes(StandardCharsets.UTF_8), result.output());
        assertArrayEquals("err".getBytes(StandardCharsets.UTF_8), result.errorStart());
        assertFalse(result.errorCut());
    }

    @Test
    public void anOutputLargerThanAPipeHoldsIsReadWhole() throws Exception {
        BoundedProcess.Result result =
                run(
                        "head -c 300000 /dev/zero; head -c 300000 /dev/zero >&2",
                        new BoundedProcess.Limits(LONG, 1_000_000, 1_000_000));
        assertEquals(BoundedProcess.Ending.EXITED, result.ending());
        assertEquals(300_000, result.output().length);
        assertEquals(300_000, result.errorStart().length);
    }

    @Test
    public void whatAToolLeftInItsStreamsBeforeItExitedIsReadWhole() throws Exception {
        // Waiting first makes the run see an exited tool on its first step: every byte is then
        // still in the streams, more than one step reads.
        Process process = start("printf '%020000d' 0; printf '%020000d' 0 >&2");
        process.waitFor();
        BoundedProcess.Result result =
                BoundedProcess.run(process, new BoundedProcess.Limits(LONG, 100_000, 100_000));
        assertEquals(BoundedProcess.Ending.EXITED, result.ending());
        assertEquals(20_000, result.output().length);
        assertEquals(20_000, result.errorStart().length);
    }

    @Test
    public void anOutputOfExactlyTheCapPasses() throws Exception {
        BoundedProcess.Result result =
                run("printf '%01000d' 0", new BoundedProcess.Limits(LONG, 1000, 100));
        assertEquals(BoundedProcess.Ending.EXITED, result.ending());
        assertEquals(1000, result.output().length);
    }

    @Test
    public void anOutputPastTheCapStopsTheToolWhileItRuns() throws Exception {
        // The tool would sleep past the time limit: only the cap ends it early.
        Process process = start("printf '%02000d' 0; exec sleep 60");
        BoundedProcess.Result result =
                BoundedProcess.run(process, new BoundedProcess.Limits(LONG, 1000, 100));
        assertEquals(BoundedProcess.Ending.OUTPUT_PAST_CAP, result.ending());
        assertTrue(result.output().length <= 1000);
        assertFalse(process.isAlive());
    }

    @Test
    public void aToolPastTheTimeLimitIsStopped() throws Exception {
        Process process = start("exec sleep 60");
        BoundedProcess.Result result =
                BoundedProcess.run(
                        process, new BoundedProcess.Limits(Duration.ofSeconds(5), 1000, 100));
        assertEquals(BoundedProcess.Ending.TIMED_OUT, result.ending());
        assertFalse(process.isAlive());
    }

    @Test
    public void theTimeLimitKeepsWhatTheErrorOutputSaid() throws Exception {
        BoundedProcess.Result result =
                run(
                        "echo waiting >&2; exec sleep 60",
                        new BoundedProcess.Limits(Duration.ofSeconds(5), 1000, 100));
        assertEquals(BoundedProcess.Ending.TIMED_OUT, result.ending());
        assertArrayEquals("waiting\n".getBytes(StandardCharsets.UTF_8), result.errorStart());
    }

    @Test
    public void anErrorOutputPastItsCapKeepsItsStartAndTheToolRunsOn() throws Exception {
        BoundedProcess.Result result =
                run(
                        "printf '%05000d' 0 >&2; printf done",
                        new BoundedProcess.Limits(LONG, 1000, 100));
        assertEquals(BoundedProcess.Ending.EXITED, result.ending());
        assertEquals(100, result.errorStart().length);
        assertTrue(result.errorCut());
        assertArrayEquals("done".getBytes(StandardCharsets.UTF_8), result.output());
    }

    @Test
    public void aToolThatReadsItsInputSeesItsEndAtOnce() throws Exception {
        // Without the input closed, cat would wait for it until the time limit.
        BoundedProcess.Result result =
                run("cat; printf done", new BoundedProcess.Limits(LONG, 1000, 100));
        assertEquals(BoundedProcess.Ending.EXITED, result.ending());
        assertArrayEquals("done".getBytes(StandardCharsets.UTF_8), result.output());
    }

    @Test
    public void aStoppedToolsChildIsStoppedToo() throws Exception {
        File pidFile = new File(folder.getRoot(), "child.pid");
        // The child sleeps past the test; only the kill of the tree ends it early.
        Process process =
                start("sleep 120 & echo $! > '" + pidFile.getPath() + "'; exec sleep 120");
        BoundedProcess.Result result =
                BoundedProcess.run(
                        process, new BoundedProcess.Limits(Duration.ofSeconds(5), 1000, 100));
        assertEquals(BoundedProcess.Ending.TIMED_OUT, result.ending());
        long pid = Long.parseLong(Files.readString(pidFile.toPath()).strip());
        Optional<ProcessHandle> child = ProcessHandle.of(pid);
        if (child.isPresent()) {
            // A killed child may still be reaped; it must end well before its own 120 s.
            child.get().onExit().get(20, TimeUnit.SECONDS);
        }
    }

    @Test
    public void aLimitAJvmArrayCannotHoldIsRefused() {
        new BoundedProcess.Limits(LONG, BoundedProcess.MAX_CAP_BYTES, BoundedProcess.MAX_CAP_BYTES);
        assertEquals(Integer.MAX_VALUE - 8, BoundedProcess.MAX_CAP_BYTES);
        assertThrows(
                IllegalArgumentException.class,
                () -> new BoundedProcess.Limits(LONG, BoundedProcess.MAX_CAP_BYTES + 1, 0));
        assertThrows(
                IllegalArgumentException.class,
                () -> new BoundedProcess.Limits(LONG, 0, BoundedProcess.MAX_CAP_BYTES + 1));
        assertThrows(IllegalArgumentException.class, () -> new BoundedProcess.Limits(LONG, -1, 0));
        assertThrows(IllegalArgumentException.class, () -> new BoundedProcess.Limits(LONG, 0, -1));
    }

    @Test
    public void aPipeThatFailsToCloseKeepsTheResult() throws Exception {
        Process process =
                new ExitedProcess(new ClosingFails("out".getBytes(StandardCharsets.UTF_8)));
        BoundedProcess.Result result =
                BoundedProcess.run(process, new BoundedProcess.Limits(LONG, 1000, 100));
        assertEquals(BoundedProcess.Ending.EXITED, result.ending());
        assertArrayEquals("out".getBytes(StandardCharsets.UTF_8), result.output());
    }

    @Test
    public void aPipeThatFailsToCloseIsAddedToTheReadFailure() {
        Process process =
                new ExitedProcess(
                        new ClosingFails(new byte[0]) {
                            @Override
                            public int available() throws IOException {
                                throw new IOException("read");
                            }
                        });
        IOException failure =
                assertThrows(
                        IOException.class,
                        () -> BoundedProcess.run(process, new BoundedProcess.Limits(LONG, 1, 1)));
        assertEquals("read", failure.getMessage());
        assertEquals("close", failure.getSuppressed()[0].getMessage());
    }

    @Test
    public void utf8DecodesValidTextAndRefusesAnyOther() throws CharacterCodingException {
        assertEquals("é", BoundedProcess.utf8("é".getBytes(StandardCharsets.UTF_8)));
        assertThrows(
                CharacterCodingException.class,
                () -> BoundedProcess.utf8(new byte[] {'a', (byte) 0xFF}));
    }

    private BoundedProcess.Result run(String body, BoundedProcess.Limits limits) throws Exception {
        return BoundedProcess.run(start(body), limits);
    }

    private Process start(String body) throws IOException {
        File tool = new File(folder.newFolder(), "tool");
        Files.writeString(tool.toPath(), "#!/bin/sh\n" + body + "\n");
        assertTrue(tool.setExecutable(true));
        return new ProcessBuilder(List.of(tool.getPath())).start();
    }

    /** A stream that holds {@code bytes} and fails when it is closed. */
    private static class ClosingFails extends FilterInputStream {
        ClosingFails(byte[] bytes) {
            super(new ByteArrayInputStream(bytes));
        }

        @Override
        public void close() throws IOException {
            throw new IOException("close");
        }
    }

    /** A process that has exited with code 0, whose output is {@code out}. */
    private static final class ExitedProcess extends Process {
        private final InputStream out;

        ExitedProcess(InputStream out) {
            this.out = out;
        }

        @Override
        public OutputStream getOutputStream() {
            return OutputStream.nullOutputStream();
        }

        @Override
        public InputStream getInputStream() {
            return out;
        }

        @Override
        public InputStream getErrorStream() {
            return InputStream.nullInputStream();
        }

        @Override
        public int waitFor() {
            return 0;
        }

        @Override
        public int exitValue() {
            return 0;
        }

        @Override
        public boolean isAlive() {
            return false;
        }

        @Override
        public void destroy() {}
    }
}
