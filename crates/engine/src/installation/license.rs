/// Four retail builds have an empty implementation of this particular call.
/// Other editions must consult the original Windows credential store.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum LicenseService {
    EmptyRetailCall,
    #[default]
    Windows,
}

impl LicenseService {
    pub(super) fn from_image(image: &[u8]) -> Self {
        let read = |at: usize| -> Option<u32> {
            Some(u32::from_le_bytes(
                image.get(at..at.checked_add(4)?)?.try_into().ok()?,
            ))
        };
        let signature = read(0x3c).and_then(|pe| {
            let pe = usize::try_from(pe).ok()?;
            if image.get(pe..pe.checked_add(4)?)? != b"PE\0\0" {
                return None;
            }
            Some((read(pe.checked_add(8)?)?, read(pe.checked_add(80)?)?))
        });
        match signature {
            Some(
                (0x542fdd1a, 0x239000)
                | (0x57f34e90, 0x22b000)
                | (0x50ff9d36, 0x1c7000)
                | (0x4e3312d9, 0x1c2000),
            ) => Self::EmptyRetailCall,
            _ => Self::Windows,
        }
    }

    pub(crate) fn status(self, value_name: &[u8]) -> i32 {
        match self {
            Self::EmptyRetailCall => 0,
            Self::Windows => crate::platform_services::license_status(value_name),
        }
    }
}
