package dev.yoricamera.app.camera

import dev.yoricamera.app.camera.CameraLensCatalog.FpsPair
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class CameraLensCatalogTest {
    @Test
    fun regular60fps_whenAeRangeAndMinFrameDurationAllow60() {
        val caps = CameraLensCatalog.resolveFpsCapabilities(
            width = 1920,
            height = 1080,
            regularFpsRanges = listOf(FpsPair(15, 30), FpsPair(30, 30), FpsPair(30, 60), FpsPair(60, 60)),
            minFrameDurationNs = 16_666_666L,
            highSpeedFpsRangesForSize = emptyList(),
            supportsMtkHfps60 = false,
            isLogicalWide = false,
        )

        assertEquals(listOf(30, 60), caps.map { it.fps })
        val cap60 = caps.first { it.fps == 60 }
        assertEquals(FpsStreamMode.REGULAR, cap60.mode)
        assertEquals(60, cap60.minFps)
        assertEquals(60, cap60.maxFps)
    }

    @Test
    fun xiaomi13TPro_backUsesMtkHfps60_andNeverMisclassifies30to120() {
        // Real Xiaomi 13T Pro (23088PND5R) Back camera profile from yori_diag.txt:
        // regular AE ranges max 30fps, highSpeed only has [30,120]/[120,120]/[30,240],
        // and MediaTek availableHfpsModes contains 1.
        val caps = CameraLensCatalog.resolveFpsCapabilities(
            width = 1920,
            height = 1080,
            regularFpsRanges = listOf(FpsPair(10, 10), FpsPair(15, 15), FpsPair(5, 30), FpsPair(30, 30)),
            minFrameDurationNs = 33_333_333L,
            highSpeedFpsRangesForSize = listOf(FpsPair(30, 120), FpsPair(120, 120), FpsPair(30, 240)),
            supportsMtkHfps60 = true,
            isLogicalWide = false,
        )

        assertEquals(listOf(30, 60), caps.map { it.fps })
        val cap60 = caps.first { it.fps == 60 }
        assertEquals(FpsStreamMode.MTK_HFPS, cap60.mode)
        assertEquals(60, cap60.minFps)
        assertEquals(60, cap60.maxFps)
    }

    @Test
    fun xiaomi13TPro_logicalWideStays30fpsRegularSoZoom06Works() {
        // Real Xiaomi 13T Pro logical WIDE (id=0, wideZoom=0.6): must NOT use MTK_HFPS or HIGH_SPEED.
        val caps = CameraLensCatalog.resolveFpsCapabilities(
            width = 1920,
            height = 1080,
            regularFpsRanges = listOf(FpsPair(5, 30), FpsPair(30, 30)),
            minFrameDurationNs = 33_333_333L,
            highSpeedFpsRangesForSize = listOf(FpsPair(30, 120), FpsPair(120, 120)),
            supportsMtkHfps60 = true,
            isLogicalWide = true,
        )

        assertEquals(listOf(30), caps.map { it.fps })
        assertEquals(FpsStreamMode.REGULAR, caps.first().mode)
    }

    @Test
    fun xiaomi13TPro_frontWithOnly120fpsSlowMoStays30fpsOnly() {
        // HighSpeed [30, 120] is a 30fps preview burst for 120fps slow-mo, NOT 60fps!
        val caps = CameraLensCatalog.resolveFpsCapabilities(
            width = 1920,
            height = 1080,
            regularFpsRanges = listOf(FpsPair(5, 30), FpsPair(30, 30)),
            minFrameDurationNs = 33_333_333L,
            highSpeedFpsRangesForSize = listOf(FpsPair(30, 120), FpsPair(120, 120)),
            supportsMtkHfps60 = false,
            isLogicalWide = false,
        )

        assertEquals(listOf(30), caps.map { it.fps })
    }

    @Test
    fun true60fpsHighSpeedRange_isAcceptedForNonLogicalWide() {
        val caps = CameraLensCatalog.resolveFpsCapabilities(
            width = 1920,
            height = 1080,
            regularFpsRanges = listOf(FpsPair(15, 30), FpsPair(30, 30)),
            minFrameDurationNs = 33_333_333L,
            highSpeedFpsRangesForSize = listOf(FpsPair(30, 60), FpsPair(60, 60), FpsPair(30, 120)),
            supportsMtkHfps60 = false,
            isLogicalWide = false,
        )

        assertEquals(listOf(30, 60), caps.map { it.fps })
        val cap60 = caps.first { it.fps == 60 }
        assertEquals(FpsStreamMode.HIGH_SPEED, cap60.mode)
        assertEquals(60, cap60.minFps)
        assertEquals(60, cap60.maxFps)
    }

    @Test
    fun mtkHfpsMaxResolutionTripletParsing() {
        assertTrue(
            CameraLensCatalog.mtkHfpsSupports60(
                modes = intArrayOf(0, 1),
                maxResolutions = intArrayOf(3840, 2160, 60),
                hasSessionKey = true,
                width = 1920,
                height = 1080,
            ),
        )
        assertFalse(
            CameraLensCatalog.mtkHfpsSupports60(
                modes = intArrayOf(0),
                maxResolutions = intArrayOf(3840, 2160, 60),
                hasSessionKey = true,
                width = 1920,
                height = 1080,
            ),
        )
        assertFalse(
            CameraLensCatalog.mtkHfpsSupports60(
                modes = intArrayOf(0, 1),
                maxResolutions = intArrayOf(1280, 720, 60),
                hasSessionKey = true,
                width = 1920,
                height = 1080,
            ),
        )
    }
}
