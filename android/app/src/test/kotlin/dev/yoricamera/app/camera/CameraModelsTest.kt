package dev.yoricamera.app.camera

import org.junit.Assert.assertEquals
import org.junit.Test

class CameraModelsTest {

    @Test
    fun resolutionPresets_matchSpecEvenDimensions() {
        for (preset in ResolutionOption.STANDARD_PRESETS) {
            assertEquals(0, preset.width % 2)
            assertEquals(0, preset.height % 2)
        }
        assertEquals(1280, ResolutionOption.HD_720P.width)
        assertEquals(720, ResolutionOption.HD_720P.height)
        assertEquals(1920, ResolutionOption.FHD_1080P.width)
        assertEquals(1080, ResolutionOption.FHD_1080P.height)
    }

    @Test
    fun bitratePresets_cover2_4_8Mbps() {
        assertEquals(
            listOf(2_000_000, 4_000_000, 8_000_000),
            BitratePreset.entries.map { it.bps },
        )
    }
}
