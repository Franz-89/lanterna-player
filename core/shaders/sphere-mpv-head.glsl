// Lanterna: 360 degree video (equirectangular or dual fisheye) -> rectilinear (perspective) view, on the GPU.
//
// One mpv/libplacebo user shader hooked at MAIN (the decoded frame converted to RGB, before scaling
// and colour management, so HDR and hardware decoding keep working untouched). The hook resizes the
// image to the output size (window, with `keepaspect=no`), so the perspective image is rendered at
// the final resolution and mpv's own scaler then runs 1:1. The pixel aspect is read from
// `target_size`: the picture is always rectilinear with square pixels, whatever the 2:1 source or
// the window shape. The horizontal field of view is the knob; the vertical one follows the aspect.
//
// All parameters are DYNAMIC: mpv updates them through `glsl-shader-opts` without recompiling.
// Angles are degrees.
//   eq_yaw    turn to the right (+)               eq_pitch  look up (+)
//   eq_roll   tilt the horizon clockwise (+)     eq_fov    horizontal field of view
//   eq_stereo 0 mono, 1 top-bottom, 2 left-right (only the first eye, top or left, is sampled)
//   eq_cov_h / eq_cov_v  angular coverage of the source picture (360 x 180 for a full sphere,
//                        180 x 180 for VR180); outside it the view is black
//   eq_off_h / eq_off_v  where the middle of the source picture lies on the sphere, to the right (+)
//                        and up (+), degrees (a crop of a panorama is not centred; 0 otherwise);
//                        the coverage is measured around it
//   eq_mode   0 equirectangular source, 1 dual fisheye (two circles side by side, Insta360),
//             2 equi-angular cubemap (GoPro MAX: two strips of three faces side by side)
//
// Equi-angular cubemap (eq_mode 2): the frame is two strips side by side, each as high as the frame
// (H) and (3 H + 64) wide: the left strip holds the left, front and right faces, the right strip the
// down, back and up faces turned a quarter. The face core is H - 32 pixels for 90 degrees with the angle
// linear in pixels. The centre face is core + 32 wide (a margin of 16 each side), the outer faces are
// core + 64 wide and each is two halves, one per lens, that repeat 64 pixels around the stitch line
// through the face centre; the halves are blended inside that repetition. No parameters besides the
// frame size. See core/src/video360/gopro.rs.
//
// Dual fisheye (eq_mode 1), per lens N = 1 (left half of the frame) and 2 (right half):
//   eq_lN_u / eq_lN_v  centre of the circle, normalised over the whole frame
//   eq_lN_r            image radius at eq_lN_hfov from the axis, as a fraction of the frame height
//   eq_lN_yaw / eq_lN_pitch / eq_lN_roll  where the lens looks and its turn about its axis
//   eq_lN_hfov         angle from the axis to the edge of the circle (half the field of view)
//   eq_lN_k1 .. k5     lens distortion polynomial (see below); all 0 = equidistant
//   eq_lv_IJ           levelling: row I, column J of the rotation from the levelled world to the
//                      camera (from its accelerometer), applied before looking up the lenses; the
//                      identity when off. In eq_mode 0 it is the pose of the picture (the turn from
//                      the levelled world to the camera), applied before the picture is looked up.
// Lens model: the image radius of a ray at angle theta from the axis is
//   r * HOOKED_size.y / hfov * theta_d,  theta_d = theta * (1 + k1 theta^2 + k2 theta^4 + ... + k5 theta^10)
// (theta in radians; the polynomial of the DJI Osmo 360 calibration). With all k zero this is the plain
// equidistant model, and eq_lN_r is the radius at hfov; with a polynomial it only scales the radius
// (a focal length in disguise), because the edge of the circle is no longer at theta = hfov in
// theta_d terms. The blend weight below follows theta, not theta_d. Where both lenses see a ray (the band around the seam) their pictures are
// blended with weights that fall smoothly to 0 at each lens's edge; where neither does, black.

//!PARAM eq_yaw
//!DESC 360: yaw
//!TYPE DYNAMIC float
//!MINIMUM -720
//!MAXIMUM 720
0.0

//!PARAM eq_pitch
//!DESC 360: pitch
//!TYPE DYNAMIC float
//!MINIMUM -90
//!MAXIMUM 90
0.0

//!PARAM eq_roll
//!DESC 360: roll
//!TYPE DYNAMIC float
//!MINIMUM -180
//!MAXIMUM 180
0.0

//!PARAM eq_fov
//!DESC 360: horizontal field of view
//!TYPE DYNAMIC float
//!MINIMUM 5
//!MAXIMUM 170
90.0

//!PARAM eq_stereo
//!DESC 360: stereo layout (0 mono, 1 top-bottom, 2 left-right)
//!TYPE DYNAMIC int
//!MINIMUM 0
//!MAXIMUM 2
0

//!PARAM eq_cov_h
//!DESC 360: horizontal coverage of the source
//!TYPE DYNAMIC float
//!MINIMUM 10
//!MAXIMUM 360
360.0

//!PARAM eq_cov_v
//!DESC 360: vertical coverage of the source
//!TYPE DYNAMIC float
//!MINIMUM 10
//!MAXIMUM 180
180.0

//!PARAM eq_off_h
//!DESC 360: longitude of the middle of the source
//!TYPE DYNAMIC float
//!MINIMUM -180
//!MAXIMUM 180
0.0

//!PARAM eq_off_v
//!DESC 360: latitude of the middle of the source
//!TYPE DYNAMIC float
//!MINIMUM -90
//!MAXIMUM 90
0.0

//!PARAM eq_mode
//!DESC 360: source projection (0 equirectangular, 1 dual fisheye, 2 equi-angular cubemap)
//!TYPE DYNAMIC int
//!MINIMUM 0
//!MAXIMUM 2
0

//!PARAM eq_l1_u
//!DESC 360: lens 1 centre u
//!TYPE DYNAMIC float
//!MINIMUM 0
//!MAXIMUM 1
0.25

//!PARAM eq_l1_v
//!DESC 360: lens 1 centre v
//!TYPE DYNAMIC float
//!MINIMUM 0
//!MAXIMUM 1
0.5

//!PARAM eq_l1_r
//!DESC 360: lens 1 radius
//!TYPE DYNAMIC float
//!MINIMUM 0.05
//!MAXIMUM 2
0.5

//!PARAM eq_l1_yaw
//!DESC 360: lens 1 yaw
//!TYPE DYNAMIC float
//!MINIMUM -360
//!MAXIMUM 360
0.0

//!PARAM eq_l1_pitch
//!DESC 360: lens 1 pitch
//!TYPE DYNAMIC float
//!MINIMUM -90
//!MAXIMUM 90
0.0

//!PARAM eq_l1_roll
//!DESC 360: lens 1 roll
//!TYPE DYNAMIC float
//!MINIMUM -360
//!MAXIMUM 360
0.0

//!PARAM eq_l1_hfov
//!DESC 360: lens 1 half field of view
//!TYPE DYNAMIC float
//!MINIMUM 30
//!MAXIMUM 150
100.0

//!PARAM eq_l1_k1
//!DESC 360: lens 1 distortion coefficient k1
//!TYPE DYNAMIC float
//!MINIMUM -10
//!MAXIMUM 10
0.0

//!PARAM eq_l1_k2
//!DESC 360: lens 1 distortion coefficient k2
//!TYPE DYNAMIC float
//!MINIMUM -10
//!MAXIMUM 10
0.0

//!PARAM eq_l1_k3
//!DESC 360: lens 1 distortion coefficient k3
//!TYPE DYNAMIC float
//!MINIMUM -10
//!MAXIMUM 10
0.0

//!PARAM eq_l1_k4
//!DESC 360: lens 1 distortion coefficient k4
//!TYPE DYNAMIC float
//!MINIMUM -10
//!MAXIMUM 10
0.0

//!PARAM eq_l1_k5
//!DESC 360: lens 1 distortion coefficient k5
//!TYPE DYNAMIC float
//!MINIMUM -10
//!MAXIMUM 10
0.0

//!PARAM eq_l2_u
//!DESC 360: lens 2 centre u
//!TYPE DYNAMIC float
//!MINIMUM 0
//!MAXIMUM 1
0.75

//!PARAM eq_l2_v
//!DESC 360: lens 2 centre v
//!TYPE DYNAMIC float
//!MINIMUM 0
//!MAXIMUM 1
0.5

//!PARAM eq_l2_r
//!DESC 360: lens 2 radius
//!TYPE DYNAMIC float
//!MINIMUM 0.05
//!MAXIMUM 2
0.5

//!PARAM eq_l2_yaw
//!DESC 360: lens 2 yaw
//!TYPE DYNAMIC float
//!MINIMUM -360
//!MAXIMUM 360
180.0

//!PARAM eq_l2_pitch
//!DESC 360: lens 2 pitch
//!TYPE DYNAMIC float
//!MINIMUM -90
//!MAXIMUM 90
0.0

//!PARAM eq_l2_roll
//!DESC 360: lens 2 roll
//!TYPE DYNAMIC float
//!MINIMUM -360
//!MAXIMUM 360
0.0

//!PARAM eq_l2_hfov
//!DESC 360: lens 2 half field of view
//!TYPE DYNAMIC float
//!MINIMUM 30
//!MAXIMUM 150
100.0

//!PARAM eq_l2_k1
//!DESC 360: lens 2 distortion coefficient k1
//!TYPE DYNAMIC float
//!MINIMUM -10
//!MAXIMUM 10
0.0

//!PARAM eq_l2_k2
//!DESC 360: lens 2 distortion coefficient k2
//!TYPE DYNAMIC float
//!MINIMUM -10
//!MAXIMUM 10
0.0

//!PARAM eq_l2_k3
//!DESC 360: lens 2 distortion coefficient k3
//!TYPE DYNAMIC float
//!MINIMUM -10
//!MAXIMUM 10
0.0

//!PARAM eq_l2_k4
//!DESC 360: lens 2 distortion coefficient k4
//!TYPE DYNAMIC float
//!MINIMUM -10
//!MAXIMUM 10
0.0

//!PARAM eq_l2_k5
//!DESC 360: lens 2 distortion coefficient k5
//!TYPE DYNAMIC float
//!MINIMUM -10
//!MAXIMUM 10
0.0

//!PARAM eq_lv_00
//!DESC 360: levelling rotation, row 0 column 0
//!TYPE DYNAMIC float
//!MINIMUM -1
//!MAXIMUM 1
1.0

//!PARAM eq_lv_01
//!DESC 360: levelling rotation, row 0 column 1
//!TYPE DYNAMIC float
//!MINIMUM -1
//!MAXIMUM 1
0.0

//!PARAM eq_lv_02
//!DESC 360: levelling rotation, row 0 column 2
//!TYPE DYNAMIC float
//!MINIMUM -1
//!MAXIMUM 1
0.0

//!PARAM eq_lv_10
//!DESC 360: levelling rotation, row 1 column 0
//!TYPE DYNAMIC float
//!MINIMUM -1
//!MAXIMUM 1
0.0

//!PARAM eq_lv_11
//!DESC 360: levelling rotation, row 1 column 1
//!TYPE DYNAMIC float
//!MINIMUM -1
//!MAXIMUM 1
1.0

//!PARAM eq_lv_12
//!DESC 360: levelling rotation, row 1 column 2
//!TYPE DYNAMIC float
//!MINIMUM -1
//!MAXIMUM 1
0.0

//!PARAM eq_lv_20
//!DESC 360: levelling rotation, row 2 column 0
//!TYPE DYNAMIC float
//!MINIMUM -1
//!MAXIMUM 1
0.0

//!PARAM eq_lv_21
//!DESC 360: levelling rotation, row 2 column 1
//!TYPE DYNAMIC float
//!MINIMUM -1
//!MAXIMUM 1
0.0

//!PARAM eq_lv_22
//!DESC 360: levelling rotation, row 2 column 2
//!TYPE DYNAMIC float
//!MINIMUM -1
//!MAXIMUM 1
1.0

//!HOOK MAIN
//!BIND HOOKED
//!WIDTH OUTPUT.w
//!HEIGHT OUTPUT.h
//!DESC 360: equirectangular, dual fisheye or cubemap to perspective

// The names the projection functions (sphere.glsl) use, over the parameters above and the frame.
#define uSize HOOKED_size
#define uTarget target_size
#define sphere_tex(uv) HOOKED_tex(uv)
#define uYaw eq_yaw
#define uPitch eq_pitch
#define uRoll eq_roll
#define uFov eq_fov
#define uCovH eq_cov_h
#define uCovV eq_cov_v
#define uOffH eq_off_h
#define uOffV eq_off_v
#define uStereo eq_stereo
#define uMode eq_mode
#define uL1Geo vec4(eq_l1_u, eq_l1_v, eq_l1_r, eq_l1_hfov)
#define uL1Rot vec3(eq_l1_yaw, eq_l1_pitch, eq_l1_roll)
#define uL1Ka vec4(eq_l1_k1, eq_l1_k2, eq_l1_k3, eq_l1_k4)
#define uL1K5 eq_l1_k5
#define uL2Geo vec4(eq_l2_u, eq_l2_v, eq_l2_r, eq_l2_hfov)
#define uL2Rot vec3(eq_l2_yaw, eq_l2_pitch, eq_l2_roll)
#define uL2Ka vec4(eq_l2_k1, eq_l2_k2, eq_l2_k3, eq_l2_k4)
#define uL2K5 eq_l2_k5
#define uLv0 vec3(eq_lv_00, eq_lv_01, eq_lv_02)
#define uLv1 vec3(eq_lv_10, eq_lv_11, eq_lv_12)
#define uLv2 vec3(eq_lv_20, eq_lv_21, eq_lv_22)
// The cubemap's layout is fixed (the GoPro MAX strip) and the frame is the strip: margin 16, overlap 64.
#define uEac vec4(HOOKED_size.y - 32.0, 16.0, 64.0, HOOKED_size.y)
#define eac_scale() 1.0

