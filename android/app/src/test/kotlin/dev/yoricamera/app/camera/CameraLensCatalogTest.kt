package dev.yoricamera.app.camera

import dev.yoricamera.app.camera.CameraLensCatalog.FpsPair
import org.junit.Assert.assertEquals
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
            hasCamcorderHighSpeed60 = false,
        )

        assertEquals(listOf(30, 60), caps.map { it.fps })
        val cap60 = caps.first { it.fps == 60 }
        assertEquals(FpsStreamMode.REGULAR, cap60.mode)
        assertEquals(60, cap60.minFps)
        assertEquals(60, cap60.maxFps)
    }

    @Test
    fun highSpeed60fps_detectedForXiaomiMediaTekHalWith30fpsRegularRangesOnly() {
        // Xiaomi 13T Pro / MediaTek HAL pattern: regular ranges capped at 30fps,
        // 60fps exposed via Constrained High-Speed Video for 1080p.
        val caps = CameraLensCatalog.resolveFpsCapabilities(
            width = 1920,
            height = 1080,
            regularFpsRanges = listOf(FpsPair(15, 15), FpsPair(15, 30), FpsPair(30, 30)),
            minFrameDurationNs = 33_333_333L,
            highSpeedFpsRangesForSize = listOf(FpsPair(30, 60), FpsPair(60, 60), FpsPair(30, 120)),
            hasCamcorderHighSpeed60 = true,
        )

        assertEquals(listOf(30, 60), caps.map { it.fps })
        val cap60 = caps.first { it.fps == 60 }
        assertEquals(FpsStreamMode.HIGH_SPEED, cap60.mode)
        assertEquals(60, cap60.minFps)
        assertEquals(60, cap60.maxFps)
    }

    @Test
    fun regular60fps_detectedEvenWhenMinFrameDurationConservativelyReports33ms() {
        // Vendor HAL exposes [30, 60] in regular AE ranges while reporting 33.3ms minFrameDuration.
        val caps = CameraLensCatalog.resolveFpsCapabilities(
            width = 1920,
            height = 1080,
            regularFpsRanges = listOf(FpsPair(15, 30), FpsPair(30, 30), FpsPair(30, 60)),
            minFrameDurationNs = 33_333_333L,
            highSpeedFpsRangesForSize = emptyList(),
            hasCamcorderHighSpeed60 = false,
        )

        assertEquals(listOf(30, 60), caps.map { it.fps })
        val cap60 = caps.first { it.fps == 60 }
        assertEquals(FpsStreamMode.REGULAR, cap60.mode)
        assertEquals(30, cap60.minFps)
        assertEquals(60, cap60.maxFps)
    }

    @Test
    fun camcorderHighSpeedFallback_enables60fpsWhenProfilePresent() {
        val caps = CameraLensCatalog.resolveFpsCapabilities(
            width = 1280,
            height = 720,
            regularFpsRanges = listOf(FpsPair(30, 30)),
            minFrameDurationNs = 33_333_333L,
            highSpeedFpsRangesForSize = emptyList(),
            hasCamcorderHighSpeed60 = true,
        )

        assertEquals(listOf(30, 60), caps.map { it.fps })
        assertEquals(FpsStreamMode.REGULAR, caps.first { it.fps == 60 }.mode)
    }

    @Test
    fun truly30fpsOnlyLens_stays30fpsOnly() {
        val caps = CameraLensCatalog.resolveFpsCapabilities(
            width = 1920,
            height = 1080,
            regularFpsRanges = listOf(FpsPair(15, 30), FpsPair(30, 30)),
            minFrameDurationNs = 33_333_333L,
            highSpeedFpsRangesForSize = emptyList(),
            hasCamcorderHighSpeed60 = false,
        )

        assertEquals(listOf(30), caps.map { it.fps })
    }
}
