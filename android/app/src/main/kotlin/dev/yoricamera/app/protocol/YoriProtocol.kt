package dev.yoricamera.app.protocol

import java.io.ByteArrayOutputStream

/**
 * Single Source of Truth: docs/protocol.md (v1)
 *
 * Packet layout (14-byte Big Endian header + payload_len bytes of H.264 Annex-B NAL data):
 * - Bytes  0..3 : payload_len (u32 BE, 1..16,777,216)
 * - Bytes  4..11: pts_us (u64 BE)
 * - Byte   12   : flags (u8: bit0=FLAG_CONFIG, bit1=FLAG_KEYFRAME, bit2..7=0)
 * - Byte   13   : rotation (u8: 0=0deg, 1=90deg CW, 2=180deg, 3=270deg CW)
 */
object YoriProtocol {
    const val SOCKET_NAME = "yoricamera_video"
    const val HEADER_LEN = 14
    const val MIN_PAYLOAD_LEN = 1
    const val MAX_PAYLOAD_LEN = 16 * 1024 * 1024 // 16 MiB

    const val FLAG_CONFIG = 0x01
    const val FLAG_KEYFRAME = 0x02
    private const val KNOWN_FLAGS_MASK = FLAG_CONFIG or FLAG_KEYFRAME

    enum class RotationCode(val wireValue: Byte, val degreesCw: Int) {
        DEG_0(0, 0),
        DEG_90(1, 90),
        DEG_180(2, 180),
        DEG_270(3, 270);

        companion object {
            fun fromDegreesCw(degrees: Int): RotationCode {
                val normalized = ((degrees % 360) + 360) % 360
                return when (normalized) {
                    0 -> DEG_0
                    90 -> DEG_90
                    180 -> DEG_180
                    270 -> DEG_270
                    else -> throw IllegalArgumentException("Rotation must be a multiple of 90, got $degrees")
                }
            }
        }
    }

    /**
     * Writes the fixed 14-byte Big Endian protocol header into [out] (length >= 14).
     */
    fun writeHeader(
        out: ByteArray,
        payloadLen: Int,
        ptsUs: Long,
        flags: Int,
        rotation: RotationCode,
    ) {
        require(out.size >= HEADER_LEN) { "Header buffer must be at least $HEADER_LEN bytes" }
        require(payloadLen in MIN_PAYLOAD_LEN..MAX_PAYLOAD_LEN) {
            "payloadLen out of range: $payloadLen"
        }

        val safePts = ptsUs.coerceAtLeast(0L)
        out[0] = ((payloadLen ushr 24) and 0xFF).toByte()
        out[1] = ((payloadLen ushr 16) and 0xFF).toByte()
        out[2] = ((payloadLen ushr 8) and 0xFF).toByte()
        out[3] = (payloadLen and 0xFF).toByte()

        out[4] = ((safePts ushr 56) and 0xFF).toByte()
        out[5] = ((safePts ushr 48) and 0xFF).toByte()
        out[6] = ((safePts ushr 40) and 0xFF).toByte()
        out[7] = ((safePts ushr 32) and 0xFF).toByte()
        out[8] = ((safePts ushr 24) and 0xFF).toByte()
        out[9] = ((safePts ushr 16) and 0xFF).toByte()
        out[10] = ((safePts ushr 8) and 0xFF).toByte()
        out[11] = (safePts and 0xFF).toByte()

        // Reserved bits (0xFC) must always be 0 on the sender side.
        out[12] = (flags and KNOWN_FLAGS_MASK).toByte()
        out[13] = rotation.wireValue
    }

    /**
     * Computes the clockwise rotation angle needed by the Linux PC receiver to render
     * an upright image from raw Camera2 -> MediaCodec sensor frames.
     *
     * @param sensorOrientationDeg CameraCharacteristics.SENSOR_ORIENTATION (0/90/180/270)
     * @param displayRotationDeg Display rotation in degrees matching Surface.ROTATION_* (0/90/180/270)
     * @param isFrontFacing True for LENS_FACING_FRONT, false for LENS_FACING_BACK
     */
    fun computeUprightRotation(
        sensorOrientationDeg: Int,
        displayRotationDeg: Int,
        isFrontFacing: Boolean,
    ): RotationCode {
        val deg = if (isFrontFacing) {
            (sensorOrientationDeg + displayRotationDeg) % 360
        } else {
            (sensorOrientationDeg - displayRotationDeg + 360) % 360
        }
        return RotationCode.fromDegreesCw(deg)
    }

    /**
     * Extracts Annex-B SPS (NAL type 7) and PPS (NAL type 8) units from a combined
     * CONFIG+KEYFRAME buffer so reconnect replay sends clean codec configuration only.
     * Returns null if no SPS/PPS NAL units are found.
     */
    fun extractParameterSets(data: ByteArray, offset: Int = 0, length: Int = data.size - offset): ByteArray? {
        if (length <= 4) return null
        val endLimit = offset + length
        val starts = ArrayList<Int>(4)
        val scLengths = ArrayList<Int>(4)

        var i = offset
        while (i <= endLimit - 3) {
            if (i <= endLimit - 4 &&
                data[i] == 0.toByte() &&
                data[i + 1] == 0.toByte() &&
                data[i + 2] == 0.toByte() &&
                data[i + 3] == 1.toByte()
            ) {
                starts.add(i)
                scLengths.add(4)
                i += 4
            } else if (data[i] == 0.toByte() &&
                data[i + 1] == 0.toByte() &&
                data[i + 2] == 1.toByte()
            ) {
                starts.add(i)
                scLengths.add(3)
                i += 3
            } else {
                i += 1
            }
        }

        if (starts.isEmpty()) return null
        val out = ByteArrayOutputStream(64)
        for (idx in starts.indices) {
            val nalStart = starts[idx]
            val headerIdx = nalStart + scLengths[idx]
            val nalEnd = if (idx + 1 < starts.size) starts[idx + 1] else endLimit
            if (headerIdx >= nalEnd) continue
            val nalType = data[headerIdx].toInt() and 0x1F
            if (nalType == 7 || nalType == 8) {
                out.write(data, nalStart, nalEnd - nalStart)
            }
        }
        return if (out.size() > 0) out.toByteArray() else null
    }
}
