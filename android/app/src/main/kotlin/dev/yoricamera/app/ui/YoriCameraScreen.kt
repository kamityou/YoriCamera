package dev.yoricamera.app.ui

import android.content.res.Configuration
import android.graphics.SurfaceTexture
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import dev.yoricamera.app.camera.BitratePreset
import dev.yoricamera.app.camera.CameraUiState
import dev.yoricamera.app.camera.LensOption
import dev.yoricamera.app.camera.ResolutionOption
import dev.yoricamera.app.ui.theme.YoriColors
import dev.yoricamera.app.ui.theme.YoriMotion
import dev.yoricamera.app.ui.theme.YoriShapes
import dev.yoricamera.app.ui.theme.YoriTextStyles

@Composable
fun YoriCameraScreen(
    uiState: CameraUiState,
    isImmersive: Boolean,
    hasCameraPermission: Boolean,
    displaySurfaceRotation: Int,
    onRequestPermission: () -> Unit,
    onOpenSettings: () -> Unit,
    canRequestPermissionAgain: Boolean,
    onSurfaceAvailable: (SurfaceTexture) -> Unit,
    onSurfaceDestroyed: () -> Unit,
    onToggleImmersive: () -> Unit,
    onSelectLens: (LensOption) -> Unit,
    onSelectResolution: (ResolutionOption) -> Unit,
    onSelectFps: (Int) -> Unit,
    onSelectBitrate: (BitratePreset) -> Unit,
) {
    if (!hasCameraPermission) {
        CameraPermissionScreen(
            canRequestAgain = canRequestPermissionAgain,
            onRequestPermission = onRequestPermission,
            onOpenSettings = onOpenSettings,
        )
        return
    }

    val isLandscape = LocalConfiguration.current.orientation == Configuration.ORIENTATION_LANDSCAPE

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(YoriColors.CarbonDarkSolid),
    ) {
        // Full-bleed live camera preview (the visual hero)
        CameraPreviewView(
            bufferWidth = uiState.selectedResolution.width,
            bufferHeight = uiState.selectedResolution.height,
            sensorOrientation = uiState.selectedLens?.sensorOrientation ?: 90,
            displaySurfaceRotation = displaySurfaceRotation,
            onSurfaceAvailable = onSurfaceAvailable,
            onSurfaceDestroyed = onSurfaceDestroyed,
            modifier = Modifier.fillMaxSize(),
        )

        // One-tap immersive mode toggle across the unobstructed preview area
        Box(
            modifier = Modifier
                .fillMaxSize()
                .semantics { contentDescription = if (isImmersive) "操作パネルを表示" else "没入モードへ切替" }
                .clickable(
                    interactionSource = remember { MutableInteractionSource() },
                    indication = null,
                    onClick = onToggleImmersive,
                ),
        )

        // Whisper-quiet status dot in immersive mode only (SPEC §4.3)
        AnimatedVisibility(
            visible = isImmersive,
            enter = fadeIn(tween(YoriMotion.HUD_ENTER_MS, easing = YoriMotion.HudEnterEasing)),
            exit = fadeOut(tween(YoriMotion.HUD_EXIT_MS, easing = YoriMotion.HudExitEasing)),
            modifier = Modifier
                .align(Alignment.TopStart)
                .safeDrawingPadding()
                .padding(14.dp),
        ) {
            ImmersiveStatusDot(isPcConnected = uiState.isPcConnected)
        }

        // Control HUD (Status strip + Portrait bottom bar OR Landscape right side rail)
        AnimatedVisibility(
            visible = !isImmersive,
            enter = fadeIn(tween(YoriMotion.HUD_ENTER_MS, easing = YoriMotion.HudEnterEasing)),
            exit = fadeOut(tween(YoriMotion.HUD_EXIT_MS, easing = YoriMotion.HudExitEasing)),
            modifier = Modifier.fillMaxSize(),
        ) {
            Box(modifier = Modifier.fillMaxSize()) {
                // Top minimal status badge
                Column(
                    horizontalAlignment = if (isLandscape) Alignment.Start else Alignment.CenterHorizontally,
                    modifier = Modifier
                        .align(if (isLandscape) Alignment.TopStart else Alignment.TopCenter)
                        .then(
                            if (isLandscape) {
                                Modifier.safeDrawingPadding().padding(12.dp)
                            } else {
                                Modifier.statusBarsPadding().padding(top = 12.dp, start = 12.dp, end = 12.dp)
                            },
                        ),
                ) {
                    StatusBadge(uiState = uiState)
                    val err = uiState.errorMessage
                    if (err != null) {
                        Spacer(modifier = Modifier.height(6.dp))
                        ErrorBanner(message = err)
                    }
                }

                // Adaptive MVP Control Surface (4 controls only: Lens, Resolution, FPS, Bitrate)
                if (isLandscape) {
                    LandscapeSideRail(
                        uiState = uiState,
                        onSelectLens = onSelectLens,
                        onSelectResolution = onSelectResolution,
                        onSelectFps = onSelectFps,
                        onSelectBitrate = onSelectBitrate,
                        modifier = Modifier
                            .align(Alignment.CenterEnd)
                            .safeDrawingPadding()
                            .padding(end = 12.dp, top = 8.dp, bottom = 8.dp),
                    )
                } else {
                    PortraitBottomBar(
                        uiState = uiState,
                        onSelectLens = onSelectLens,
                        onSelectResolution = onSelectResolution,
                        onSelectFps = onSelectFps,
                        onSelectBitrate = onSelectBitrate,
                        modifier = Modifier
                            .align(Alignment.BottomCenter)
                            .navigationBarsPadding()
                            .padding(horizontal = 12.dp, vertical = 12.dp),
                    )
                }
            }
        }
    }
}

@Composable
private fun ImmersiveStatusDot(isPcConnected: Boolean) {
    val dotColor by animateColorAsState(
        targetValue = if (isPcConnected) YoriColors.ElectricBlue else YoriColors.PaleSilver.copy(alpha = 0.55f),
        animationSpec = tween(YoriMotion.COLOR_TRANSITION_MS),
        label = "immersiveDotColor",
    )
    Box(
        modifier = Modifier
            .size(14.dp)
            .clip(CircleShape)
            .background(YoriColors.CarbonDarkSubtle),
        contentAlignment = Alignment.Center,
    ) {
        Box(
            modifier = Modifier
                .size(6.dp)
                .clip(CircleShape)
                .background(dotColor),
        )
    }
}

@Composable
private fun StatusBadge(uiState: CameraUiState) {
    val dotColor by animateColorAsState(
        targetValue = if (uiState.isPcConnected) YoriColors.ElectricBlue else YoriColors.SilverFog,
        animationSpec = tween(YoriMotion.COLOR_TRANSITION_MS),
        label = "statusDotColor",
    )
    val stateLabel = when {
        uiState.isReconfiguring -> "切替中"
        uiState.isPcConnected -> "配信中"
        else -> "待機中"
    }
    val fpsDisplay = if (uiState.isStreaming && uiState.actualFps > 0) {
        "${uiState.actualFps}fps"
    } else {
        "${uiState.selectedFps}fps"
    }

    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        modifier = Modifier
            .clip(YoriShapes.StatusBadge)
            .background(YoriColors.CarbonDarkSurface)
            .padding(horizontal = 12.dp, vertical = 8.dp),
    ) {
        Box(
            modifier = Modifier
                .size(7.dp)
                .clip(CircleShape)
                .background(dotColor),
        )
        Text(
            text = stateLabel,
            style = YoriTextStyles.StatusPrimary,
            color = YoriColors.PureWhite,
        )
        Box(
            modifier = Modifier
                .width(1.dp)
                .height(12.dp)
                .background(YoriColors.HairlineDivider),
        )
        Text(
            text = "${uiState.selectedResolution.label} · $fpsDisplay · ${uiState.selectedBitrate.shortLabel}",
            style = YoriTextStyles.TelemetryNumeric,
            color = YoriColors.PaleSilver,
        )
    }
}

@Composable
private fun ErrorBanner(message: String) {
    Box(
        modifier = Modifier
            .clip(YoriShapes.StatusBadge)
            .background(YoriColors.CarbonDarkSurface)
            .padding(horizontal = 12.dp, vertical = 6.dp),
    ) {
        Text(
            text = message,
            style = YoriTextStyles.TelemetryNumeric,
            color = YoriColors.PureWhite,
        )
    }
}

/**
 * Portrait bottom control bar (下部操作バー) — compact translucent Carbon Dark surface
 * containing strictly the 4 MVP controls with >= 48.dp touch targets.
 */
@Composable
private fun PortraitBottomBar(
    uiState: CameraUiState,
    onSelectLens: (LensOption) -> Unit,
    onSelectResolution: (ResolutionOption) -> Unit,
    onSelectFps: (Int) -> Unit,
    onSelectBitrate: (BitratePreset) -> Unit,
    modifier: Modifier = Modifier,
) {
    Column(
        verticalArrangement = Arrangement.spacedBy(8.dp),
        modifier = modifier
            .fillMaxWidth()
            .widthIn(max = 520.dp)
            .clip(YoriShapes.HudContainer)
            .background(YoriColors.CarbonDarkSurface)
            // Intercept clicks on the panel so taps near controls never toggle immersive mode
            .clickable(
                interactionSource = remember { MutableInteractionSource() },
                indication = null,
                onClick = {},
            )
            .padding(10.dp),
    ) {
        // Row 1: Lens selector (前面 / 背面 / 広角 if supported)
        if (uiState.availableLenses.isNotEmpty()) {
            Row(
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                modifier = Modifier.fillMaxWidth(),
            ) {
                for (lens in uiState.availableLenses) {
                    YoriSegmentButton(
                        label = lens.type.label,
                        selected = uiState.selectedLens == lens,
                        enabled = !uiState.isReconfiguring,
                        onClick = { onSelectLens(lens) },
                        modifier = Modifier.weight(1f),
                    )
                }
            }
        }

        // Row 2: Resolution + FPS
        Row(
            horizontalArrangement = Arrangement.spacedBy(10.dp),
            modifier = Modifier.fillMaxWidth(),
        ) {
            Row(
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                modifier = Modifier.weight(1.1f),
            ) {
                for (res in uiState.availableResolutions) {
                    YoriSegmentButton(
                        label = res.label,
                        selected = uiState.selectedResolution == res,
                        enabled = !uiState.isReconfiguring,
                        onClick = { onSelectResolution(res) },
                        modifier = Modifier.weight(1f),
                    )
                }
            }

            Row(
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                modifier = Modifier.weight(0.9f),
            ) {
                for (fps in listOf(30, 60)) {
                    val supported = fps in uiState.availableFps
                    YoriSegmentButton(
                        label = "${fps}fps",
                        selected = uiState.selectedFps == fps,
                        enabled = supported && !uiState.isReconfiguring,
                        onClick = { onSelectFps(fps) },
                        modifier = Modifier.weight(1f),
                    )
                }
            }
        }

        // Row 3: Bitrate presets (2 / 4 / 8 Mbps)
        Row(
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            modifier = Modifier.fillMaxWidth(),
        ) {
            for (bitrate in BitratePreset.entries) {
                YoriSegmentButton(
                    label = bitrate.label,
                    selected = uiState.selectedBitrate == bitrate,
                    enabled = !uiState.isReconfiguring,
                    onClick = { onSelectBitrate(bitrate) },
                    modifier = Modifier.weight(1f),
                )
            }
        }
    }
}

/**
 * Landscape right side rail (右サイドレール) — narrow vertical rail anchored to right edge
 * so the live preview stays horizontally unobstructed.
 */
@Composable
private fun LandscapeSideRail(
    uiState: CameraUiState,
    onSelectLens: (LensOption) -> Unit,
    onSelectResolution: (ResolutionOption) -> Unit,
    onSelectFps: (Int) -> Unit,
    onSelectBitrate: (BitratePreset) -> Unit,
    modifier: Modifier = Modifier,
) {
    Column(
        verticalArrangement = Arrangement.spacedBy(10.dp),
        modifier = modifier
            .width(184.dp)
            .clip(YoriShapes.HudContainer)
            .background(YoriColors.CarbonDarkSurface)
            .clickable(
                interactionSource = remember { MutableInteractionSource() },
                indication = null,
                onClick = {},
            )
            .verticalScroll(rememberScrollState())
            .padding(10.dp),
    ) {
        if (uiState.availableLenses.isNotEmpty()) {
            RailGroup(title = "レンズ") {
                Row(
                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    for (lens in uiState.availableLenses) {
                        YoriSegmentButton(
                            label = lens.type.label,
                            selected = uiState.selectedLens == lens,
                            enabled = !uiState.isReconfiguring,
                            onClick = { onSelectLens(lens) },
                            modifier = Modifier.weight(1f),
                        )
                    }
                }
            }
        }

        RailGroup(title = "解像度") {
            Row(
                horizontalArrangement = Arrangement.spacedBy(4.dp),
                modifier = Modifier.fillMaxWidth(),
            ) {
                for (res in uiState.availableResolutions) {
                    YoriSegmentButton(
                        label = res.label,
                        selected = uiState.selectedResolution == res,
                        enabled = !uiState.isReconfiguring,
                        onClick = { onSelectResolution(res) },
                        modifier = Modifier.weight(1f),
                    )
                }
            }
        }

        RailGroup(title = "FPS") {
            Row(
                horizontalArrangement = Arrangement.spacedBy(4.dp),
                modifier = Modifier.fillMaxWidth(),
            ) {
                for (fps in listOf(30, 60)) {
                    val supported = fps in uiState.availableFps
                    YoriSegmentButton(
                        label = "$fps",
                        selected = uiState.selectedFps == fps,
                        enabled = supported && !uiState.isReconfiguring,
                        onClick = { onSelectFps(fps) },
                        modifier = Modifier.weight(1f),
                    )
                }
            }
        }

        RailGroup(title = "ビットレート") {
            Row(
                horizontalArrangement = Arrangement.spacedBy(4.dp),
                modifier = Modifier.fillMaxWidth(),
            ) {
                for (bitrate in BitratePreset.entries) {
                    YoriSegmentButton(
                        label = bitrate.shortLabel,
                        selected = uiState.selectedBitrate == bitrate,
                        enabled = !uiState.isReconfiguring,
                        onClick = { onSelectBitrate(bitrate) },
                        modifier = Modifier.weight(1f),
                    )
                }
            }
        }
    }
}

@Composable
private fun RailGroup(
    title: String,
    content: @Composable () -> Unit,
) {
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(
            text = title,
            style = YoriTextStyles.SectionCaption,
            color = YoriColors.SilverFog,
        )
        content()
    }
}

/**
 * Tesla-inspired flat segment control:
 * - Minimum touch target 48.dp x 48.dp (DESIGN.md §10.4)
 * - Sharp 4.dp corners, zero shadows, zero decorative borders
 * - Single Electric Blue (#3E6AE1) active highlight
 * - Tabular numerals ("tnum") + responsive 0.97 scale press feedback on GPU
 */
@Composable
private fun YoriSegmentButton(
    label: String,
    selected: Boolean,
    enabled: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val interactionSource = remember { MutableInteractionSource() }
    val pressed by interactionSource.collectIsPressedAsState()

    val scale by animateFloatAsState(
        targetValue = if (pressed && enabled) 0.97f else 1f,
        animationSpec = tween(YoriMotion.PRESS_MS, easing = YoriMotion.PressEasing),
        label = "segmentPressScale",
    )

    val bgColor by animateColorAsState(
        targetValue = when {
            selected -> YoriColors.ElectricBlue
            !enabled -> YoriColors.SegmentDisabled
            else -> YoriColors.SegmentIdle
        },
        animationSpec = tween(YoriMotion.COLOR_TRANSITION_MS),
        label = "segmentBg",
    )

    val textColor by animateColorAsState(
        targetValue = when {
            selected -> YoriColors.PureWhite
            !enabled -> YoriColors.SilverFog.copy(alpha = 0.55f)
            else -> YoriColors.PaleSilver
        },
        animationSpec = tween(YoriMotion.COLOR_TRANSITION_MS),
        label = "segmentText",
    )

    Box(
        contentAlignment = Alignment.Center,
        modifier = modifier
            .defaultMinSize(minWidth = 48.dp, minHeight = 48.dp)
            .graphicsLayer {
                scaleX = scale
                scaleY = scale
            }
            .clip(YoriShapes.Control)
            .background(bgColor)
            .semantics {
                this.selected = selected
                this.role = Role.Tab
            }
            .clickable(
                enabled = enabled,
                interactionSource = interactionSource,
                indication = null,
                onClick = onClick,
            )
            .padding(horizontal = 6.dp, vertical = 8.dp),
    ) {
        Text(
            text = label,
            style = YoriTextStyles.ControlLabel,
            color = textColor,
            maxLines = 1,
            textAlign = TextAlign.Center,
        )
    }
}

@Composable
private fun CameraPermissionScreen(
    canRequestAgain: Boolean,
    onRequestPermission: () -> Unit,
    onOpenSettings: () -> Unit,
) {
    val interactionSource = remember { MutableInteractionSource() }
    val pressed by interactionSource.collectIsPressedAsState()
    val scale by animateFloatAsState(
        targetValue = if (pressed) 0.97f else 1f,
        animationSpec = tween(YoriMotion.PRESS_MS, easing = YoriMotion.PressEasing),
        label = "ctaPressScale",
    )

    Box(
        contentAlignment = Alignment.Center,
        modifier = Modifier
            .fillMaxSize()
            .background(YoriColors.CarbonDarkSolid)
            .safeDrawingPadding()
            .padding(horizontal = 32.dp),
    ) {
        Column(
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(16.dp),
            modifier = Modifier.widthIn(max = 360.dp),
        ) {
            Text(
                text = "YoriCamera",
                style = YoriTextStyles.PermissionTitle,
                color = YoriColors.PureWhite,
            )
            Text(
                text = "USB 経由で Linux PC へ映像を送るため、カメラ権限のみを使用します。ネットワーク通信は一切行いません。",
                style = YoriTextStyles.PermissionBody,
                color = YoriColors.PaleSilver,
                textAlign = TextAlign.Center,
            )
            Spacer(modifier = Modifier.height(8.dp))
            Box(
                contentAlignment = Alignment.Center,
                modifier = Modifier
                    .fillMaxWidth()
                    .defaultMinSize(minWidth = 48.dp, minHeight = 48.dp)
                    .graphicsLayer {
                        scaleX = scale
                        scaleY = scale
                    }
                    .clip(YoriShapes.Control)
                    .background(YoriColors.ElectricBlue)
                    .clickable(
                        interactionSource = interactionSource,
                        indication = null,
                        onClick = if (canRequestAgain) onRequestPermission else onOpenSettings,
                    )
                    .padding(horizontal = 24.dp, vertical = 14.dp),
            ) {
                Text(
                    text = if (canRequestAgain) "カメラを許可" else "アプリ設定を開く",
                    style = YoriTextStyles.ControlLabel,
                    color = YoriColors.PureWhite,
                )
            }
        }
    }
}
