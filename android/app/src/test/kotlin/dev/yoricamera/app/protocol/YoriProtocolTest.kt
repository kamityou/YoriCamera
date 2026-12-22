package dev.yoricamera.app.protocol

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test

class YoriProtocolTest {

    @Test
    fun writeHeader_encodesBigEndianAndMasksReservedFlags() {
        val header = ByteArray(YoriProtocol.HEADER_LEN)
        YoriProtocol.writeHeader(
            out = header,
            payloadLen = 0x00010203,
            ptsUs = 0x0102030405060708L,
            flags = YoriProtocol.FLAG_CONFIG or YoriProtocol.FLAG_KEYFRAME or 0xFC,
            rotation = YoriProtocol.RotationCode.DEG_270,
        )

        val expected = byteArrayOf(
            0x00, 0x01, 0x02, 0x03, // payload_len
            0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, // pts_us
            0x03, // reserved bits cleared to 0
            0x03, // 270 deg CW
        )
        assertArrayEquals(expected, header)
    }

    @Test(expected = IllegalArgumentException::class)
    fun writeHeader_rejectsZeroPayloadLength() {
        val header = ByteArray(YoriProtocol.HEADER_LEN)
        YoriProtocol.writeHeader(header, 0, 0L, 0, YoriProtocol.RotationCode.DEG_0)
    }

    @Test(expected = IllegalArgumentException::class)
    fun writeHeader_rejectsOversizePayloadLength() {
        val header = ByteArray(YoriProtocol.HEADER_LEN)
        YoriProtocol.writeHeader(
            header,
            YoriProtocol.MAX_PAYLOAD_LEN + 1,
            0L,
            0,
            YoriProtocol.RotationCode.DEG_0,
        )
    }

    @Test
    fun computeUprightRotation_rearCameraStandardSensor90() {
        assertEquals(
            YoriProtocol.RotationCode.DEG_90,
            YoriProtocol.computeUprightRotation(90, 0, isFrontFacing = false),
        )
        assertEquals(
            YoriProtocol.RotationCode.DEG_0,
            YoriProtocol.computeUprightRotation(90, 90, isFrontFacing = false),
        )
        assertEquals(
            YoriProtocol.RotationCode.DEG_270,
            YoriProtocol.computeUprightRotation(90, 180, isFrontFacing = false),
        )
        assertEquals(
            YoriProtocol.RotationCode.DEG_180,
            YoriProtocol.computeUprightRotation(90, 270, isFrontFacing = false),
        )
    }

    @Test
    fun computeUprightRotation_frontCameraStandardSensor270() {
        assertEquals(
            YoriProtocol.RotationCode.DEG_270,
            YoriProtocol.computeUprightRotation(270, 0, isFrontFacing = true),
        )
        assertEquals(
            YoriProtocol.RotationCode.DEG_0,
            YoriProtocol.computeUprightRotation(270, 90, isFrontFacing = true),
        )
        assertEquals(
            YoriProtocol.RotationCode.DEG_90,
            YoriProtocol.computeUprightRotation(270, 180, isFrontFacing = true),
        )
        assertEquals(
            YoriProtocol.RotationCode.DEG_180,
            YoriProtocol.computeUprightRotation(270, 270, isFrontFacing = true),
        )
    }

    @Test
    fun extractParameterSets_separatesSpsAndPpsFromCombinedIdrBuffer() {
        val sps = byteArrayOf(0x00, 0x00, 0x00, 0x01, 0x67, 0x42, 0x00, 0x1F)
        val pps = byteArrayOf(0x00, 0x00, 0x01, 0x68, 0xCE.toByte(), 0x3C)
        val idr = byteArrayOf(0x00, 0x00, 0x00, 0x01, 0x65, 0x88.toByte(), 0x84.toByte())
        val combined = sps + pps + idr

        val extracted = YoriProtocol.extractParameterSets(combined)
        assertNotNull(extracted)
        assertArrayEquals(sps + pps, extracted)
    }

    @Test
    fun extractParameterSets_returnsNullWhenOnlySlicePresent() {
        val slice = byteArrayOf(0x00, 0x00, 0x00, 0x01, 0x41, 0x9A.toByte(), 0x01)
        assertNull(YoriProtocol.extractParameterSets(slice))
    }
}
