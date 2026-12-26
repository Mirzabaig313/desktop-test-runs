package dev.framebind.host.plugin

import dev.framebind.host.plugin.WireVectors.hexBytes
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

/**
 * The Kotlin codec against `plugins/codec-vectors.txt`, the vectors the Rust codec's tests read
 * (its header documents the format). Every line of the file runs.
 */
class CodecTest {
    /** One op of a valid line. */
    private sealed class Op {
        data class U8(val v: Int) : Op()
        data class U32(val v: Long) : Op()
        data class U64(val v: Long) : Op()
        data class I64(val v: Long) : Op()
        /** Compared by its raw bits, so NaN payloads and -0.0 count. */
        data class F64(val bits: Long) : Op()
        data class Bool(val v: Boolean) : Op()
        class Bytes(val v: ByteArray) : Op()
        data class Str(val v: String) : Op()
        data class ListLen(val n: Long) : Op()
        object None : Op()
        object Some : Op()
    }

    /** A bare read of the invalid section; `List` carries `list_min`. */
    private sealed class ReadOp {
        object U8 : ReadOp()
        object U32 : ReadOp()
        object U64 : ReadOp()
        object I64 : ReadOp()
        object F64 : ReadOp()
        object Bool : ReadOp()
        object Bytes : ReadOp()
        object Str : ReadOp()
        object Option : ReadOp()
        data class ListLen(val min: Int) : ReadOp()
    }

    private class Valid(val line: String, val ops: List<Op>, val bytes: ByteArray)
    private class Invalid(
        val line: String,
        val ops: List<ReadOp>,
        val bytes: ByteArray,
        val kind: DecodeException.Kind,
    )

    private fun parseOp(op: String): Op {
        // Split at the FIRST '=': a str value may hold more.
        val eq = op.indexOf('=')
        val kind = if (eq < 0) op else op.substring(0, eq)
        val value = if (eq < 0) "" else op.substring(eq + 1)
        return when (kind) {
            "u8" -> Op.U8(value.toInt())
            "u32" -> Op.U32(value.toLong())
            "u64" -> Op.U64(java.lang.Long.parseUnsignedLong(value))
            "i64" -> Op.I64(value.toLong())
            "f64" -> Op.F64(value.toDouble().toRawBits())
            "f64bits" ->
                Op.F64(Double.fromBits(java.lang.Long.parseUnsignedLong(value, 16)).toRawBits())
            "bool" -> when (value) {
                "0" -> Op.Bool(false)
                "1" -> Op.Bool(true)
                else -> error("bool $value")
            }
            "bytes" -> Op.Bytes(hexBytes(value))
            "str" -> Op.Str(value)
            "list" -> Op.ListLen(value.toLong())
            "none" -> Op.None
            "some" -> Op.Some
            else -> error("unknown op $op")
        }
    }

    private fun parseReadOp(op: String): ReadOp = when (op) {
        "u8" -> ReadOp.U8
        "u32" -> ReadOp.U32
        "u64" -> ReadOp.U64
        "i64" -> ReadOp.I64
        "f64" -> ReadOp.F64
        "bool" -> ReadOp.Bool
        "bytes" -> ReadOp.Bytes
        "str" -> ReadOp.Str
        "option" -> ReadOp.Option
        else -> if (op.startsWith("list_min=")) {
            ReadOp.ListLen(op.removePrefix("list_min=").toInt())
        } else {
            error("unknown read op $op")
        }
    }

    private fun vectors(): Pair<List<Valid>, List<Invalid>> {
        val stream = javaClass.getResourceAsStream("/codec-vectors.txt")
            ?: error("codec-vectors.txt not on the test classpath")
        val text = stream.use { String(it.readBytes(), Charsets.UTF_8) }
        val valid = mutableListOf<Valid>()
        val invalid = mutableListOf<Invalid>()
        var inInvalid = false
        for (line in text.split('\n')) {
            if (line == "# invalid") {
                inInvalid = true
                continue
            }
            if (line.isEmpty() || line.startsWith("#")) continue
            val parts = line.split(" => ")
            if (inInvalid) {
                require(parts.size == 3) { "bad invalid line $line" }
                val kind = DecodeException.Kind.valueOf(parts[2])
                val ops = parts[0].split(',').map(::parseReadOp)
                invalid += Invalid(line, ops, hexBytes(parts[1]), kind)
            } else {
                require(parts.size == 2) { "bad valid line $line" }
                valid += Valid(line, parts[0].split(',').map(::parseOp), hexBytes(parts[1]))
            }
        }
        return valid to invalid
    }

    private fun write(w: MessageWriter, ops: List<Op>) {
        for (op in ops) {
            when (op) {
                is Op.U8 -> w.u8(op.v)
                is Op.U32 -> w.u32(op.v)
                is Op.U64 -> w.u64(op.v)
                is Op.I64 -> w.i64(op.v)
                is Op.F64 -> w.f64(Double.fromBits(op.bits))
                is Op.Bool -> w.bool(op.v)
                is Op.Bytes -> w.bytes(op.v)
                is Op.Str -> w.str(op.v)
                is Op.ListLen -> w.listLen(op.n.toInt())
                Op.None -> w.none()
                Op.Some -> w.some()
            }
        }
    }

    private fun readChecked(r: MessageReader, ops: List<Op>, line: String) {
        for (op in ops) {
            when (op) {
                is Op.U8 -> assertEquals(line, op.v, r.u8())
                is Op.U32 -> assertEquals(line, op.v, r.u32())
                is Op.U64 -> assertEquals(line, op.v, r.u64())
                is Op.I64 -> assertEquals(line, op.v, r.i64())
                is Op.F64 -> assertEquals(line, op.bits, r.f64().toRawBits())
                is Op.Bool -> assertEquals(line, op.v, r.bool())
                is Op.Bytes -> assertArrayEquals(line, op.v, r.bytes())
                is Op.Str -> assertEquals(line, op.v, r.str())
                is Op.ListLen -> assertEquals(line, op.n, r.listLen(1).toLong())
                Op.None -> assertEquals(line, false, r.option())
                Op.Some -> assertEquals(line, true, r.option())
            }
        }
    }

    private fun readBlind(r: MessageReader, ops: List<ReadOp>) {
        for (op in ops) {
            when (op) {
                ReadOp.U8 -> r.u8()
                ReadOp.U32 -> r.u32()
                ReadOp.U64 -> r.u64()
                ReadOp.I64 -> r.i64()
                ReadOp.F64 -> r.f64()
                ReadOp.Bool -> r.bool()
                ReadOp.Bytes -> r.bytes()
                ReadOp.Str -> r.str()
                ReadOp.Option -> r.option()
                is ReadOp.ListLen -> r.listLen(op.min)
            }
        }
    }

    private fun asReadOps(ops: List<Op>): List<ReadOp> = ops.map { op ->
        when (op) {
            is Op.U8 -> ReadOp.U8
            is Op.U32 -> ReadOp.U32
            is Op.U64 -> ReadOp.U64
            is Op.I64 -> ReadOp.I64
            is Op.F64 -> ReadOp.F64
            is Op.Bool -> ReadOp.Bool
            is Op.Bytes -> ReadOp.Bytes
            is Op.Str -> ReadOp.Str
            is Op.ListLen -> ReadOp.ListLen(1)
            Op.None, Op.Some -> ReadOp.Option
        }
    }

    @Test
    fun everyVectorEncodesToItsHexAndDecodesBack() {
        val (valid, _) = vectors()
        // The file has 33 valid lines today; a parser that skipped most of them would fail here.
        assertTrue("${valid.size} valid vectors", valid.size >= 16)
        for (v in valid) {
            val w = MessageWriter()
            write(w, v.ops)
            assertEquals(
                "encoding ${v.line}",
                WireVectors.hexText(v.bytes),
                WireVectors.hexText(w.finish()),
            )
            val r = MessageReader(v.bytes)
            readChecked(r, v.ops, v.line)
            r.finish()
        }
    }

    @Test
    fun everyInvalidVectorFailsWithItsKind() {
        val (_, invalid) = vectors()
        assertEquals(
            "every kind has a vector",
            DecodeException.Kind.values().toSet(),
            invalid.map { it.kind }.toSet(),
        )
        for (v in invalid) {
            val r = MessageReader(v.bytes)
            try {
                readBlind(r, v.ops)
                r.finish()
                fail("${v.line} decoded")
            } catch (e: DecodeException) {
                assertEquals(v.line, v.kind, e.kind)
            }
        }
    }

    @Test
    fun noPrefixOfAValidMessageThrowsAnythingButDecodeException() {
        val (valid, _) = vectors()
        for (v in valid) {
            val readOps = asReadOps(v.ops)
            for (cut in 0 until v.bytes.size) {
                val r = MessageReader(v.bytes.copyOf(cut))
                // A cut message is always short of something: it never decodes clean, and any
                // throw other than DecodeException fails the test as it propagates.
                try {
                    readBlind(r, readOps)
                    r.finish()
                    fail("${v.line} cut at $cut decoded")
                } catch (e: DecodeException) {
                    // expected
                }
            }
        }
    }

    @Test
    fun aFailedReadDoesNotMoveTheReader() {
        val r = MessageReader(byteArrayOf(1, 2, 0))
        assertEquals(DecodeException.Kind.Truncated, kindOf { r.u32() })
        assertEquals(1, r.u8())
        val r2 = MessageReader(byteArrayOf(2, 1))
        assertEquals(DecodeException.Kind.BadBool, kindOf { r2.bool() })
        assertEquals(DecodeException.Kind.BadTag, kindOf { r2.option() })
        assertEquals(2, r2.u8())
    }

    @Test
    fun aHugeCountIsRefusedWithoutOverflow() {
        val ff = 0xff.toByte()
        assertEquals(
            DecodeException.Kind.Truncated,
            kindOf { MessageReader(byteArrayOf(ff, ff, ff, ff, 1, 2, 3)).bytes() },
        )
        assertEquals(
            DecodeException.Kind.TooLong,
            kindOf { MessageReader(byteArrayOf(ff, ff, ff, ff)).listLen(1) },
        )
        // count * minItemBytes must not overflow into a small number.
        assertEquals(
            DecodeException.Kind.TooLong,
            kindOf { MessageReader(byteArrayOf(ff, ff, ff, ff, 0)).listLen(Int.MAX_VALUE) },
        )
        assertEquals(
            "exactly what is left fits",
            2,
            MessageReader(byteArrayOf(2, 0, 0, 0, 0, 0)).listLen(1),
        )
    }

    @Test
    fun theWriterRefusesValuesItsTypeCannotHold() {
        for (bad in listOf<(MessageWriter) -> Unit>(
            { it.u8(256) },
            { it.u8(-1) },
            { it.u32(-1) },
            { it.u32(1L shl 32) },
            { it.listLen(-1) },
        )) {
            try {
                bad(MessageWriter())
                fail("accepted")
            } catch (e: IllegalArgumentException) {
                // expected
            }
        }
        try {
            MessageReader(ByteArray(4)).listLen(0)
            fail("minItemBytes 0 accepted")
        } catch (e: IllegalArgumentException) {
            // expected: 0 would check nothing
        }
    }

    @Test
    fun strIsStrictUtf8WhateverTheRuntimeDecoder() {
        fun str(h: String) = MessageReader(hexBytes("%02x000000".format(h.length / 2) + h)).str()
        // Valid edges: U+007F, U+0080, U+07FF, U+0800, U+D7FF, U+E000, U+FFFF, U+10000, U+10FFFF.
        val valid = mapOf(
            "7f" to "\u007f", "c280" to "\u0080", "dfbf" to "\u07ff", "e0a080" to "\u0800",
            "ed9fbf" to "\ud7ff", "ee8080" to "\ue000", "efbfbf" to "\uffff",
            "f0908080" to "\ud800\udc00", "f48fbfbf" to "\udbff\udfff",
        )
        for ((h, text) in valid) assertEquals(h, text, str(h))
        val invalid = listOf(
            "80", "bf", // a lone continuation byte
            "c0af", "c1bf", "e080af", "e09fbf", "f08080af", "f08fbfbf", // overlong forms
            "eda080", "edbfbf", // encoded surrogates
            "f4908080", "f5808080", "f8", "ff", // above U+10FFFF, or no such lead byte
            "c2", "e282", "f09f98", // cut short
            "c241", "e228a1", "f0289fbf", // a bad continuation byte
        )
        for (h in invalid) assertEquals(h, DecodeException.Kind.BadUtf8, kindOf { str(h) })
    }

    private fun kindOf(read: () -> Unit): DecodeException.Kind? = try {
        read()
        null
    } catch (e: DecodeException) {
        e.kind
    }
}
