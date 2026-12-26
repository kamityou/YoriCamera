package dev.yoricamera.app.camera

import android.graphics.SurfaceTexture
import android.hardware.camera2.CameraAccessException
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CameraMetadata
import android.hardware.camera2.CaptureRequest
import android.hardware.camera2.params.StreamConfigurationMap
import android.media.MediaCodec
import android.media.MediaRecorder
import android.os.Build
import android.util.Log
import android.util.Range
import android.util.Size
import kotlin.math.abs

/**
 * Discovers Front, Back (standard), and optional Wide (physical or logical ultra-wide) lenses
 * along with each lens's real supported resolutions and 30/60 FPS capabilities:
 * - Standard Camera2 regular 60fps AE ranges (`REGULAR`)
 * - MediaTek Dimensity HFPS 60fps vendor session mode (`MTK_HFPS`, e.g. Xiaomi 13T Pro)
 * - Constrained High-Speed Video 60fps ranges (`HIGH_SPEED`, strictly 58..62fps — never 30-120 preview)
 */
object CameraLensCatalog {
    private const val TAG = "YoriLensCatalog"
    internal const val FPS_60_MAX_FRAME_DURATION_NS = 18_000_000L // ~55.5+ fps tolerance
    internal const val MTK_HFPS_MODE_KEY_NAME = "com.mediatek.streamingfeature.hfpsMode"
    private const val MTK_AVAILABLE_HFPS_MODES_KEY = "com.mediatek.streamingfeature.availableHfpsModes"
    private const val MTK_AVAILABLE_HFPS_MAX_RES_KEY = "com.mediatek.streamingfeature.availableHfpsMaxResolutions"

    internal data class FpsPair(val lower: Int, val upper: Int)

    private data class Candidate(
        val cameraId: String,
        val facing: Int,
        val sensorOrientation: Int,
        val minFocalLength: Float,
        val map: StreamConfigurationMap,
        val fpsRanges: List<Range<Int>>,
        val zoomRatioRange: Range<Float>?,
        val supportsConstrainedHighSpeed: Boolean,
        val requiresSessionReconfigForFps: Boolean,
        val mtkHfpsModes: IntArray?,
        val mtkHfpsMaxResolutions: IntArray?,
        val hasMtkHfpsSessionKey: Boolean,
    )

    fun discover(cameraManager: CameraManager): List<LensOption> {
        val candidates = mutableListOf<Candidate>()
        val ids = try {
            cameraManager.cameraIdList
        } catch (e: CameraAccessException) {
            Log.e(TAG, "Failed to query cameraIdList", e)
            return emptyList()
        }

        for (id in ids) {
            try {
                val chars = cameraManager.getCameraCharacteristics(id)
                val facing = chars.get(CameraCharacteristics.LENS_FACING) ?: continue
                if (facing != CameraCharacteristics.LENS_FACING_BACK &&
                    facing != CameraCharacteristics.LENS_FACING_FRONT
                ) {
                    continue
                }

                val map = chars.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP) ?: continue
                val codecSizes = map.getOutputSizes(MediaCodec::class.java)
                val previewSizes = map.getOutputSizes(SurfaceTexture::class.java)
                if (codecSizes.isNullOrEmpty() || previewSizes.isNullOrEmpty()) continue

                val sensorOrientation = chars.get(CameraCharacteristics.SENSOR_ORIENTATION) ?: 90
                val focalLengths = chars.get(CameraCharacteristics.LENS_INFO_AVAILABLE_FOCAL_LENGTHS)
                val minFocal = focalLengths?.minOrNull() ?: Float.MAX_VALUE
                val fpsRanges = chars.get(CameraCharacteristics.CONTROL_AE_AVAILABLE_TARGET_FPS_RANGES)
                    ?.toList()
                    ?: listOf(Range(30, 30))

                val zoomRange = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                    chars.get(CameraCharacteristics.CONTROL_ZOOM_RATIO_RANGE)
                } else {
                    null
                }

                val capabilities = chars.get(CameraCharacteristics.REQUEST_AVAILABLE_CAPABILITIES)
                val supportsHighSpeed = capabilities?.contains(
                    CameraMetadata.REQUEST_AVAILABLE_CAPABILITIES_CONSTRAINED_HIGH_SPEED_VIDEO,
                ) == true

                val sessionKeys = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                    chars.availableSessionKeys.orEmpty()
                } else {
                    emptyList()
                }
                val requiresSessionReconfig = sessionKeys.any {
                    it.name == CaptureRequest.CONTROL_AE_TARGET_FPS_RANGE.name
                }
                val hasMtkHfpsSessionKey = sessionKeys.any {
                    it.name == MTK_HFPS_MODE_KEY_NAME
                }

                val mtkModes = readVendorIntArray(chars, MTK_AVAILABLE_HFPS_MODES_KEY)
                val mtkMaxRes = readVendorIntArray(chars, MTK_AVAILABLE_HFPS_MAX_RES_KEY)

                val hsSizesDesc = if (supportsHighSpeed) {
                    try {
                        map.highSpeedVideoSizes?.joinToString { "${it.width}x${it.height}" } ?: "none"
                    } catch (_: Exception) {
                        "err"
                    }
                } else {
                    "unsupported"
                }

                Log.i(
                    TAG,
                    "Camera id=$id facing=$facing aeRanges=$fpsRanges hsSizes=[$hsSizesDesc] " +
                        "sessionKeyFps=$requiresSessionReconfig mtkHfpsKey=$hasMtkHfpsSessionKey " +
                        "mtkModes=${mtkModes?.contentToString()} mtkMaxRes=${mtkMaxRes?.contentToString()}",
                )

                candidates.add(
                    Candidate(
                        cameraId = id,
                        facing = facing,
                        sensorOrientation = sensorOrientation,
                        minFocalLength = minFocal,
                        map = map,
                        fpsRanges = fpsRanges,
                        zoomRatioRange = zoomRange,
                        supportsConstrainedHighSpeed = supportsHighSpeed,
                        requiresSessionReconfigForFps = requiresSessionReconfig,
                        mtkHfpsModes = mtkModes,
                        mtkHfpsMaxResolutions = mtkMaxRes,
                        hasMtkHfpsSessionKey = hasMtkHfpsSessionKey,
                    ),
                )
            } catch (e: Exception) {
                Log.w(TAG, "Skipping cameraId=$id due to error: ${e.message}")
            }
        }

        val result = mutableListOf<LensOption>()

        val frontCandidate = candidates.firstOrNull { it.facing == CameraCharacteristics.LENS_FACING_FRONT }
        if (frontCandidate != null) {
            result.add(buildLensOption(LensType.FRONT, frontCandidate, wideZoomRatio = null))
        }

        val backCandidates = candidates.filter { it.facing == CameraCharacteristics.LENS_FACING_BACK }
        if (backCandidates.isNotEmpty()) {
            // Standard back camera is typically cameraId "0", or the first back camera with normal focal length.
            val mainBack = backCandidates.firstOrNull { it.cameraId == "0" } ?: backCandidates.first()
            result.add(buildLensOption(LensType.BACK, mainBack, wideZoomRatio = null))

            // Detect Wide lens:
            // 1) Separate top-level back camera with significantly shorter focal length (< 80% of main).
            val physicalWide = backCandidates
                .filter { it.cameraId != mainBack.cameraId }
                .filter { it.minFocalLength < mainBack.minFocalLength * 0.80f }
                .minByOrNull { it.minFocalLength }

            if (physicalWide != null) {
                result.add(buildLensOption(LensType.WIDE, physicalWide, wideZoomRatio = null))
            } else {
                // 2) Logical multi-camera ultra-wide exposed via CONTROL_ZOOM_RATIO_RANGE < 1.0 (API 30+).
                val zoomRange = mainBack.zoomRatioRange
                if (zoomRange != null && zoomRange.lower <= 0.75f) {
                    val targetWideZoom = zoomRange.lower.coerceIn(0.5f, 0.75f)
                    result.add(buildLensOption(LensType.WIDE, mainBack, wideZoomRatio = targetWideZoom))
                }
            }
        }

        Log.i(
            TAG,
            "Discovered lenses: " + result.joinToString { lens ->
                val capSummary = lens.supportedResolutions.joinToString { r ->
                    val caps = lens.fpsCapabilitiesByResolution[r].orEmpty()
                        .joinToString("/") { c -> "${c.fps}(${c.mode.name}:${c.minFps}-${c.maxFps})" }
                    "${r.label}=[$caps]"
                }
                "${lens.type}(id=${lens.cameraId}, sensor=${lens.sensorOrientation}, wideZoom=${lens.wideZoomRatio}, $capSummary)"
            },
        )
        return result
    }

    private fun readVendorIntArray(chars: CameraCharacteristics, keyName: String): IntArray? {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) return null
        return try {
            val key = CameraCharacteristics.Key(keyName, IntArray::class.java)
            chars.get(key)
        } catch (_: Exception) {
            null
        }
    }

    internal fun mtkHfpsSupports60(
        modes: IntArray?,
        maxResolutions: IntArray?,
        hasSessionKey: Boolean,
        width: Int,
        height: Int,
    ): Boolean {
        if (!hasSessionKey || modes == null || maxResolutions == null) return false
        if (!modes.contains(1)) return false
        var i = 0
        while (i + 2 < maxResolutions.size) {
            val maxW = maxResolutions[i]
            val maxH = maxResolutions[i + 1]
            val maxFps = maxResolutions[i + 2]
            if (maxW >= width && maxH >= height && maxFps >= 60) {
                return true
            }
            i += 3
        }
        return false
    }

    private fun buildLensOption(
        type: LensType,
        candidate: Candidate,
        wideZoomRatio: Float?,
    ): LensOption {
        val codecSizes = candidate.map.getOutputSizes(MediaCodec::class.java).orEmpty().toList()
        val previewSizes = candidate.map.getOutputSizes(SurfaceTexture::class.java).orEmpty().toSet()
        val commonSizes = codecSizes.filter { size ->
            size in previewSizes && size.width % 2 == 0 && size.height % 2 == 0
        }.ifEmpty {
            codecSizes.filter { it.width % 2 == 0 && it.height % 2 == 0 }
        }

        val resolutions = mutableListOf<ResolutionOption>()
        for (preset in ResolutionOption.STANDARD_PRESETS) {
            if (commonSizes.any { it.width == preset.width && it.height == preset.height }) {
                resolutions.add(preset)
            }
        }

        if (resolutions.isEmpty() && commonSizes.isNotEmpty()) {
            // Fallback: pick closest supported resolution to 1280x720 (preferring <= 1920x1080).
            val capped = commonSizes.filter { it.width <= 1920 && it.height <= 1080 }.ifEmpty { commonSizes }
            val fallback = capped.minByOrNull { abs(it.width * it.height - 1280 * 720) } ?: capped.first()
            resolutions.add(
                ResolutionOption(
                    width = fallback.width,
                    height = fallback.height,
                    label = "${fallback.height}p",
                ),
            )
        }

        val isLogicalWide = wideZoomRatio != null
        val regularPairs = candidate.fpsRanges.map { FpsPair(it.lower, it.upper) }
        val capsByRes = resolutions.associateWith { res ->
            val size = Size(res.width, res.height)
            val minDurationNs = queryMinFrameDurationNs(candidate.map, size)
            val highSpeedPairs = if (isLogicalWide) emptyList() else queryHighSpeedRangesForSize(candidate, size)
            val mtkHfps60 = if (isLogicalWide) {
                false
            } else {
                mtkHfpsSupports60(
                    modes = candidate.mtkHfpsModes,
                    maxResolutions = candidate.mtkHfpsMaxResolutions,
                    hasSessionKey = candidate.hasMtkHfpsSessionKey,
                    width = res.width,
                    height = res.height,
                )
            }

            resolveFpsCapabilities(
                width = res.width,
                height = res.height,
                regularFpsRanges = regularPairs,
                minFrameDurationNs = minDurationNs,
                highSpeedFpsRangesForSize = highSpeedPairs,
                supportsMtkHfps60 = mtkHfps60,
                isLogicalWide = isLogicalWide,
            )
        }

        val fpsByRes = capsByRes.mapValues { (_, caps) -> caps.map { it.fps } }

        return LensOption(
            type = type,
            cameraId = candidate.cameraId,
            sensorOrientation = candidate.sensorOrientation,
            isFrontFacing = candidate.facing == CameraCharacteristics.LENS_FACING_FRONT,
            supportedResolutions = resolutions,
            supportedFpsByResolution = fpsByRes,
            fpsRanges = candidate.fpsRanges,
            wideZoomRatio = wideZoomRatio,
            fpsCapabilitiesByResolution = capsByRes,
            requiresSessionReconfigForFps = candidate.requiresSessionReconfigForFps,
        )
    }

    private fun queryMinFrameDurationNs(map: StreamConfigurationMap, size: Size): Long {
        val candidates = listOf(
            MediaCodec::class.java,
            MediaRecorder::class.java,
            SurfaceTexture::class.java,
        )
        var bestPositive = Long.MAX_VALUE
        for (klass in candidates) {
            val dur = try {
                map.getOutputMinFrameDuration(klass, size)
            } catch (_: Exception) {
                0L
            }
            if (dur > 0L && dur < bestPositive) {
                bestPositive = dur
            }
        }
        return if (bestPositive == Long.MAX_VALUE) 0L else bestPositive
    }

    private fun queryHighSpeedRangesForSize(candidate: Candidate, size: Size): List<FpsPair> {
        if (!candidate.supportsConstrainedHighSpeed) return emptyList()
        return try {
            val hsSizes = candidate.map.highSpeedVideoSizes ?: return emptyList()
            if (hsSizes.none { it.width == size.width && it.height == size.height }) {
                return emptyList()
            }
            candidate.map.getHighSpeedVideoFpsRangesFor(size)
                ?.map { FpsPair(it.lower, it.upper) }
                ?: emptyList()
        } catch (_: Exception) {
            emptyList()
        }
    }

    /**
     * Pure-Kotlin 30/60fps capability resolver (unit-tested on JVM).
     *
     * Priority for 60fps:
     * 1. Real regular AE range in 58..62fps AND minFrameDuration <= 18ms (or 0) -> REGULAR.
     * 2. Non-logical-wide lens advertising MediaTek HFPS 60fps mode (`hfpsMode=1`) -> MTK_HFPS.
     * 3. Non-logical-wide lens with Constrained High-Speed range strictly in 58..62fps
     *    (explicitly rejects [30, 120] / [30, 240] slow-motion 30fps preview ranges!) -> HIGH_SPEED.
     * 4. Real regular AE range in 58..62fps at <= 1080p when minFrameDuration conservatively
     *    reports 33ms -> REGULAR.
     *
     * Logical ultra-wide lenses (`isLogicalWide = true`) never use MTK_HFPS or HIGH_SPEED so
     * multi-camera `CONTROL_ZOOM_RATIO < 1.0` switching stays 100% reliable.
     */
    internal fun resolveFpsCapabilities(
        width: Int,
        height: Int,
        regularFpsRanges: List<FpsPair>,
        minFrameDurationNs: Long,
        highSpeedFpsRangesForSize: List<FpsPair>,
        supportsMtkHfps60: Boolean,
        isLogicalWide: Boolean = false,
    ): List<FpsCapability> {
        val best30 = selectBestFpsPair(regularFpsRanges, 30)
        val out = mutableListOf(
            FpsCapability(
                fps = 30,
                minFps = best30.lower,
                maxFps = best30.upper,
                mode = FpsStreamMode.REGULAR,
            ),
        )

        val regular60Candidates = regularFpsRanges.filter { it.upper in 58..62 }
        // Strictly match true 60fps high-speed ranges (e.g. [60, 60] or [30, 60]), NEVER [30, 120] / [30, 240]!
        val highSpeed60Candidates = if (isLogicalWide) {
            emptyList()
        } else {
            highSpeedFpsRangesForSize.filter { it.upper in 58..62 }
        }
        val minDurationAllows60 = minFrameDurationNs == 0L || minFrameDurationNs <= FPS_60_MAX_FRAME_DURATION_NS
        val isStandardVideoSize = width <= 1920 && height <= 1080

        val cap60 = when {
            regular60Candidates.isNotEmpty() && minDurationAllows60 -> {
                val chosen = selectBestFpsPair(regular60Candidates, 60)
                FpsCapability(60, chosen.lower, chosen.upper, FpsStreamMode.REGULAR)
            }
            !isLogicalWide && supportsMtkHfps60 -> {
                FpsCapability(60, 60, 60, FpsStreamMode.MTK_HFPS)
            }
            highSpeed60Candidates.isNotEmpty() -> {
                val chosen = selectBestFpsPair(highSpeed60Candidates, 60)
                FpsCapability(60, chosen.lower, chosen.upper, FpsStreamMode.HIGH_SPEED)
            }
            regular60Candidates.isNotEmpty() && isStandardVideoSize -> {
                val chosen = selectBestFpsPair(regular60Candidates, 60)
                FpsCapability(60, chosen.lower, chosen.upper, FpsStreamMode.REGULAR)
            }
            else -> null
        }

        if (cap60 != null) {
            out.add(cap60)
        }
        return out
    }

    internal fun selectBestFpsPair(ranges: List<FpsPair>, targetFps: Int): FpsPair {
        if (ranges.isEmpty()) return FpsPair(targetFps, targetFps)

        // Prefer fixed [target, target] for steady low-latency webcam cadence.
        ranges.firstOrNull { it.lower == targetFps && it.upper == targetFps }?.let { return it }

        // Next prefer ranges whose upper matches targetFps and lower is as high as possible.
        ranges.filter { it.upper == targetFps }
            .maxByOrNull { it.lower }
            ?.let { return it }

        // Next prefer ranges containing targetFps with narrowest span.
        ranges.filter { targetFps in it.lower..it.upper }
            .minByOrNull { it.upper - it.lower }
            ?.let { return it }

        return ranges.minByOrNull { abs(it.upper - targetFps) } ?: FpsPair(30, 30)
    }

    fun selectBestFpsRange(ranges: List<Range<Int>>, targetFps: Int): Range<Int> {
        val pair = selectBestFpsPair(ranges.map { FpsPair(it.lower, it.upper) }, targetFps)
        return Range(pair.lower, pair.upper)
    }
}
