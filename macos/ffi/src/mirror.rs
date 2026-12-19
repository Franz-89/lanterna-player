//! Macros that generate the `From` conversions between a core type and its UniFFI mirror.

/// Generates `From<Core> for Ffi` and `From<Ffi> for Core` for a fieldless enum from one list of
/// variant names, so the two directions cannot drift apart. Both matches stay exhaustive.
macro_rules! mirror_enum {
    ($core:path, $ffi:ident; $($variant:ident),+ $(,)?) => {
        impl From<$core> for $ffi {
            fn from(value: $core) -> Self {
                match value {
                    $(<$core>::$variant => $ffi::$variant,)+
                }
            }
        }

        impl From<$ffi> for $core {
            fn from(value: $ffi) -> Self {
                match value {
                    $($ffi::$variant => <$core>::$variant,)+
                }
            }
        }
    };
}

pub(crate) use mirror_enum;
