//! Pure, panic-free headless WGPU device limit validation and adapter-intersected negotiation.
//!
//! Intersects requested floor and desired limits with an adapter's advertised capabilities while
//! capping 2D texture dimensions at [`MAX_HEADLESS_TEXTURE_DIMENSION`] (`4096`) to match the
//! offscreen readback ceiling. No process environment variables are read and no raw
//! [`wgpu::Limits`] fields or host-identifying strings are formatted in `Debug` or `Display`.

use std::fmt;

use crate::headless_wgpu::HeadlessWgpuError;

/// Hard 2D texture dimension ceiling for negotiated headless WGPU devices (`4096`), matching
/// [`crate::offscreen_wgpu::MAX_OFFSCREEN_DIMENSION`].
pub const MAX_HEADLESS_TEXTURE_DIMENSION: u32 = crate::offscreen_wgpu::MAX_OFFSCREEN_DIMENSION;

/// Returns the default desired headless WGPU limits derived from [`wgpu::Limits::defaults`] with
/// 1D and 2D texture dimensions capped at [`MAX_HEADLESS_TEXTURE_DIMENSION`] (`4096`), native-only
/// ray/mesh/immediate limits kept at `0`, and `max_buffer_size` retained (`256 MiB`).
pub fn default_headless_desired_limits() -> wgpu::Limits {
    let mut limits = wgpu::Limits::defaults();
    limits.max_texture_dimension_1d = limits
        .max_texture_dimension_1d
        .min(MAX_HEADLESS_TEXTURE_DIMENSION);
    limits.max_texture_dimension_2d = limits
        .max_texture_dimension_2d
        .min(MAX_HEADLESS_TEXTURE_DIMENSION);
    limits
}

fn cap_2d_texture_dimension(limits: &wgpu::Limits) -> wgpu::Limits {
    let mut capped = limits.clone();
    capped.max_texture_dimension_2d = capped
        .max_texture_dimension_2d
        .min(MAX_HEADLESS_TEXTURE_DIMENSION);
    capped
}

fn has_zero_required_u32(limits: &wgpu::Limits) -> bool {
    [
        limits.max_texture_dimension_1d,
        limits.max_texture_dimension_2d,
        limits.max_texture_dimension_3d,
        limits.max_texture_array_layers,
        limits.max_color_attachments,
        limits.max_bind_groups,
        limits.max_bind_groups_plus_vertex_buffers,
        limits.max_bindings_per_bind_group,
        limits.max_vertex_buffers,
        limits.max_vertex_attributes,
        limits.max_vertex_buffer_array_stride,
        limits.max_non_sampler_bindings,
    ]
    .contains(&0)
}

/// Validates structural invariants of explicit [`wgpu::Limits`] without panicking.
pub(crate) fn validate_explicit_limits(limits: &wgpu::Limits) -> Result<(), HeadlessWgpuError> {
    let valid_alignments = limits.min_uniform_buffer_offset_alignment.is_power_of_two()
        && limits.min_storage_buffer_offset_alignment.is_power_of_two();
    if has_zero_required_u32(limits) || limits.max_buffer_size == 0 || !valid_alignments {
        return Err(HeadlessWgpuError::InvalidConfig);
    }
    Ok(())
}

/// Validates a requested limit floor, rejecting structurally invalid values or a 2D texture floor
/// exceeding [`MAX_HEADLESS_TEXTURE_DIMENSION`] (`4096`) with
/// [`HeadlessWgpuError::InvalidConfig`].
pub fn validate_limit_floor(floor: &wgpu::Limits) -> Result<(), HeadlessWgpuError> {
    validate_explicit_limits(floor)?;
    if floor.max_texture_dimension_2d > MAX_HEADLESS_TEXTURE_DIMENSION {
        return Err(HeadlessWgpuError::InvalidConfig);
    }
    Ok(())
}

/// Programmatic floor and desired bounds for adapter-intersected headless WGPU device limit
/// negotiation via [`negotiate_adapter_limits`] and
/// [`crate::HeadlessWgpuContext::select_with_limits`].
///
/// `Debug` and `Display` emit only closed static mode labels and the static 2D texture ceiling,
/// hiding raw [`wgpu::Limits`] fields.
#[derive(Clone, PartialEq, Eq)]
pub struct LimitNegotiation {
    floor: wgpu::Limits,
    desired: wgpu::Limits,
}

impl Default for LimitNegotiation {
    fn default() -> Self {
        Self {
            floor: wgpu::Limits::downlevel_defaults(),
            desired: default_headless_desired_limits(),
        }
    }
}

impl LimitNegotiation {
    /// Negotiates up to [`MAX_HEADLESS_TEXTURE_DIMENSION`] (`4096`) while allowing graceful
    /// degradation down to [`wgpu::Limits::downlevel_defaults`].
    pub fn up_to_4k() -> Self {
        Self::default()
    }

    /// Requires at least a `4096` 2D texture dimension floor alongside downlevel baseline limits,
    /// refusing smaller adapters with [`HeadlessWgpuError::DeviceRequestFailed`].
    pub fn require_4k() -> Self {
        let mut floor = wgpu::Limits::downlevel_defaults();
        floor.max_texture_dimension_2d = MAX_HEADLESS_TEXTURE_DIMENSION;
        Self {
            floor,
            desired: default_headless_desired_limits(),
        }
    }

    /// Builds a negotiation request with a custom minimum `floor` and coherent desired limits
    /// lifted from [`default_headless_desired_limits`] (2D texture dimension capped at `4096`).
    pub fn with_floor(floor: wgpu::Limits) -> Self {
        let mut desired = default_headless_desired_limits().or_better_values_from(&floor);
        desired.max_texture_dimension_2d = desired
            .max_texture_dimension_2d
            .min(MAX_HEADLESS_TEXTURE_DIMENSION);
        Self { floor, desired }
    }

    /// Builds a negotiation request with explicit `floor` and `desired` limits.
    pub fn with_floor_and_desired(floor: wgpu::Limits, desired: wgpu::Limits) -> Self {
        Self { floor, desired }
    }

    /// Validates that `floor` and `desired` are structurally valid, `floor` does not exceed
    /// [`MAX_HEADLESS_TEXTURE_DIMENSION`], and `floor` is satisfied by the 4K-capped `desired`
    /// target.
    pub fn validate(&self) -> Result<(), HeadlessWgpuError> {
        validate_limit_floor(&self.floor)?;
        validate_explicit_limits(&self.desired)?;
        let capped_desired = cap_2d_texture_dimension(&self.desired);
        if !self.floor.check_limits(&capped_desired) {
            return Err(HeadlessWgpuError::InvalidConfig);
        }
        Ok(())
    }

    fn mode_label(&self) -> &'static str {
        if *self == Self::default() {
            "default-up-to-4k"
        } else {
            "custom-floor"
        }
    }
}

impl fmt::Debug for LimitNegotiation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LimitNegotiation")
            .field("mode", &self.mode_label())
            .field(
                "max_texture_dimension_2d_ceiling",
                &MAX_HEADLESS_TEXTURE_DIMENSION,
            )
            .finish()
    }
}

impl fmt::Display for LimitNegotiation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} (max_texture_dimension_2d <= {})",
            self.mode_label(),
            MAX_HEADLESS_TEXTURE_DIMENSION
        )
    }
}

/// Negotiates device limits by validating `request`, verifying `adapter_limits` meets
/// `request`'s floor, and intersecting the 4K-capped desired limits with `adapter_limits`.
///
/// Returns [`HeadlessWgpuError::InvalidConfig`] when `request` is structurally invalid or out of
/// range, and [`HeadlessWgpuError::DeviceRequestFailed`] when `adapter_limits` cannot satisfy
/// `request`'s floor.
pub fn negotiate_adapter_limits(
    adapter_limits: &wgpu::Limits,
    request: &LimitNegotiation,
) -> Result<wgpu::Limits, HeadlessWgpuError> {
    request.validate()?;
    let capped_desired = cap_2d_texture_dimension(&request.desired);
    if !request.floor.check_limits(adapter_limits) {
        return Err(HeadlessWgpuError::DeviceRequestFailed);
    }
    let mut negotiated = capped_desired.or_worse_values_from(adapter_limits);
    negotiated.max_texture_dimension_2d = negotiated
        .max_texture_dimension_2d
        .min(MAX_HEADLESS_TEXTURE_DIMENSION);
    if !request.floor.check_limits(&negotiated) || !negotiated.check_limits(adapter_limits) {
        return Err(HeadlessWgpuError::DeviceRequestFailed);
    }
    Ok(negotiated)
}

#[cfg(test)]
#[path = "headless_wgpu_limits_tests.rs"]
mod tests;
