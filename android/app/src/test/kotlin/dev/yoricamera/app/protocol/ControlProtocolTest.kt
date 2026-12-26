package dev.yoricamera.app.protocol

import dev.yoricamera.app.camera.BitratePreset
import dev.yoricamera.app.camera.CameraUiState
import dev.yoricamera.app.camera.LensOption
import dev.yoricamera.app.camera.LensType
import dev.yoricamera.app.camera.ResolutionOption
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ControlProtocolTest {
    @Test
    fun encodeStateJson_matchesProtocolSpec() {
        val backLens = LensOption(
            type = LensType.BACK,
            cameraId = "0",
            sensorOrientation = 90,
            isFrontFacing = false,
            supportedResolutions = listOf(ResolutionOption.HD_720P, ResolutionOption.FHD_1080P),
            supportedFpsByResolution = mapOf(
                ResolutionOption.HD_720P to listOf(30, 60),
                ResolutionOption.FHD_1080P to listOf(30, 60),
            ),
            fpsRanges = emptyList(),
        )
        val frontLens = backLens.copy(type = LensType.FRONT, cameraId = "1", isFrontFacing = true)

        val state = CameraUiState(
            availableLenses = listOf(frontLens, backLens),
            selectedLens = backLens,
            selectedResolution = ResolutionOption.FHD_1080P,
            selectedFps = 60,
            selectedBitrate = BitratePreset.MBPS_8,
            isStreaming = true,
            actualFps = 59,
        )

        val json = ControlProtocol.encodeStateJson(state)
        assertTrue(json.contains("\"type\":\"state\""))
        assertTrue(json.contains("\"lens\":\"back\""))
        assertTrue(json.contains("\"available_lenses\":[\"front\",\"back\"]"))
        assertTrue(json.contains("\"resolution\":\"1080p\""))
        assertTrue(json.contains("\"width\":1920,\"height\":1080"))
        assertTrue(json.contains("\"available_resolutions\":[\"720p\",\"1080p\"]"))
        assertTrue(json.contains("\"fps\":60"))
        assertTrue(json.contains("\"available_fps\":[30,60]"))
        assertTrue(json.contains("\"bitrate_mbps\":8"))
        assertTrue(json.contains("\"actual_fps\":59"))
        assertTrue(json.contains("\"streaming\":true"))
    }

    @Test
    fun parseCommand_handlesGetStateAndSetVariants() {
        assertEquals(
            ControlProtocol.Command.GetState,
            ControlProtocol.parseCommand("""{"type":"get_state"}"""),
        )

        val setCmd = ControlProtocol.parseCommand(
            """{"type":"set","lens":"front","resolution":"720p","fps":60,"bitrate_mbps":8}""",
        ) as ControlProtocol.Command.Set
        assertEquals(LensType.FRONT, setCmd.lens)
        assertEquals("720p", setCmd.resolutionLabel)
        assertEquals(60, setCmd.fps)
        assertEquals(BitratePreset.MBPS_8, setCmd.bitrate)

        val singleField = ControlProtocol.parseCommand("""{"type":"set","lens":"wide"}""") as ControlProtocol.Command.Set
        assertEquals(LensType.WIDE, singleField.lens)
        assertNull(singleField.resolutionLabel)
        assertNull(singleField.fps)
        assertNull(singleField.bitrate)
    }

    @Test
    fun parseCommand_rejectsInvalidOrEmptyCommands() {
        assertNull(ControlProtocol.parseCommand("not json"))
        assertNull(ControlProtocol.parseCommand("""{"type":"unknown"}"""))
        assertNull(ControlProtocol.parseCommand("""{"type":"set"}"""))
        assertNull(ControlProtocol.parseCommand("""{"type":"set","lens":"telephoto"}"""))
    }
}
