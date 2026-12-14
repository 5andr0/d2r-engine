//! Private checked background inverse; no shader/resource/World/runtime authority.
//! General4x4 DirectXMath319 reference order, SDK26100, baseline SSE2 only.
//! Matrix.inl SHA256 ec8f1ce63fa906c5121c023296e281d18935bc197a399e9039b1f850da04fbeb.
//! Copyright (c) Microsoft Corporation. MIT license: background_inverse.MIT.txt.
//! Derived from the exact proposal; no affine shortcut or zero normalization.
use crate::Result;

/// Retains the existing finite/determinant/output checks. Unsupported builds
/// refuse this route; they never select the old glam inverse as a fallback.
pub(crate) fn inverse_checked(matrix: &[f32; 16]) -> Result<[f32; 16]> {
    #[cfg(all(
        target_arch = "x86_64",
        target_feature = "sse2",
        not(any(
            target_feature = "avx",
            target_feature = "avx2",
            target_feature = "fma"
        ))
    ))]
    {
        crate::need(
            matrix.iter().all(|v| v.is_finite()),
            "Background inverse matrix nonfinite",
        )?;
        let m = glam::Mat4::from_cols_array(matrix);
        crate::need(
            m.determinant().is_finite() && m.determinant() != 0.,
            "Rock source matrix singular",
        )?;
        let (result, determinant) = sse2::inverse_raw(matrix);
        crate::need(
            determinant.is_finite() && determinant != 0.,
            "Background reference determinant nonfinite/singular",
        )?;
        crate::need(
            result.iter().all(|v| v.is_finite()),
            "Rock source inverse overflow",
        )?;
        Ok(result)
    }
    #[cfg(not(all(
        target_arch = "x86_64",
        target_feature = "sse2",
        not(any(
            target_feature = "avx",
            target_feature = "avx2",
            target_feature = "fma"
        ))
    )))]
    {
        let _ = matrix;
        Err(crate::Error::Invalid("Background reference inverse requires x86_64 baseline SSE2 without AVX/FMA; no fallback".into()))
    }
}

#[cfg(all(
    target_arch = "x86_64",
    target_feature = "sse2",
    not(any(
        target_feature = "avx",
        target_feature = "avx2",
        target_feature = "fma"
    ))
))]
mod sse2 {
    use std::arch::x86_64::*;
    unsafe fn dot4_reference(a: __m128, b: __m128) -> __m128 {
        // SAFETY: SSE2 is required by the enclosing module; registers have no memory preconditions.
        unsafe {
            let mut temp2 = b;
            let mut temp = _mm_mul_ps(a, temp2);
            temp2 = _mm_shuffle_ps::<64>(temp2, temp);
            temp2 = _mm_add_ps(temp2, temp);
            temp = _mm_shuffle_ps::<48>(temp, temp2);
            temp = _mm_add_ps(temp, temp2);
            _mm_shuffle_ps::<170>(temp, temp)
        }
    }
    #[allow(unused_mut)]
    pub(super) fn inverse_raw(matrix: &[f32; 16]) -> ([f32; 16], f32) {
        // SAFETY: x86_64/SSE2 qualification is compile-time checked. All four loads
        // and stores are unaligned accesses within sixteen-element arrays.
        unsafe {
            let rows: [__m128; 4] =
                std::array::from_fn(|i| _mm_loadu_ps(matrix.as_ptr().add(i * 4)));

            let mut v_temp1 = _mm_shuffle_ps::<68>(rows[0], rows[1]);
            let mut v_temp3 = _mm_shuffle_ps::<238>(rows[0], rows[1]);
            let mut v_temp2 = _mm_shuffle_ps::<68>(rows[2], rows[3]);
            let mut v_temp4 = _mm_shuffle_ps::<238>(rows[2], rows[3]);

            let mut mt = [_mm_setzero_ps(); 4];
            mt[0] = _mm_shuffle_ps::<136>(v_temp1, v_temp2);
            mt[1] = _mm_shuffle_ps::<221>(v_temp1, v_temp2);
            mt[2] = _mm_shuffle_ps::<136>(v_temp3, v_temp4);
            mt[3] = _mm_shuffle_ps::<221>(v_temp3, v_temp4);

            let mut v00 = _mm_shuffle_ps::<80>(mt[2], mt[2]);
            let mut v10 = _mm_shuffle_ps::<238>(mt[3], mt[3]);
            let mut v01 = _mm_shuffle_ps::<80>(mt[0], mt[0]);
            let mut v11 = _mm_shuffle_ps::<238>(mt[1], mt[1]);
            let mut v02 = _mm_shuffle_ps::<136>(mt[2], mt[0]);
            let mut v12 = _mm_shuffle_ps::<221>(mt[3], mt[1]);

            let mut d0 = _mm_mul_ps(v00, v10);
            let mut d1 = _mm_mul_ps(v01, v11);
            let mut d2 = _mm_mul_ps(v02, v12);

            v00 = _mm_shuffle_ps::<238>(mt[2], mt[2]);
            v10 = _mm_shuffle_ps::<80>(mt[3], mt[3]);
            v01 = _mm_shuffle_ps::<238>(mt[0], mt[0]);
            v11 = _mm_shuffle_ps::<80>(mt[1], mt[1]);
            v02 = _mm_shuffle_ps::<221>(mt[2], mt[0]);
            v12 = _mm_shuffle_ps::<136>(mt[3], mt[1]);

            d0 = _mm_sub_ps(d0, _mm_mul_ps(v00, v10));
            d1 = _mm_sub_ps(d1, _mm_mul_ps(v01, v11));
            d2 = _mm_sub_ps(d2, _mm_mul_ps(v02, v12));

            v11 = _mm_shuffle_ps::<93>(d0, d2);
            v00 = _mm_shuffle_ps::<73>(mt[1], mt[1]);
            v10 = _mm_shuffle_ps::<50>(v11, d0);
            v01 = _mm_shuffle_ps::<18>(mt[0], mt[0]);
            v11 = _mm_shuffle_ps::<153>(v11, d0);

            let mut v13 = _mm_shuffle_ps::<253>(d1, d2);
            v02 = _mm_shuffle_ps::<73>(mt[3], mt[3]);
            v12 = _mm_shuffle_ps::<50>(v13, d1);
            let mut v03 = _mm_shuffle_ps::<18>(mt[2], mt[2]);
            v13 = _mm_shuffle_ps::<153>(v13, d1);

            let mut c0 = _mm_mul_ps(v00, v10);
            let mut c2 = _mm_mul_ps(v01, v11);
            let mut c4 = _mm_mul_ps(v02, v12);
            let mut c6 = _mm_mul_ps(v03, v13);

            v11 = _mm_shuffle_ps::<4>(d0, d2);
            v00 = _mm_shuffle_ps::<158>(mt[1], mt[1]);
            v10 = _mm_shuffle_ps::<147>(d0, v11);
            v01 = _mm_shuffle_ps::<123>(mt[0], mt[0]);
            v11 = _mm_shuffle_ps::<38>(d0, v11);

            v13 = _mm_shuffle_ps::<164>(d1, d2);
            v02 = _mm_shuffle_ps::<158>(mt[3], mt[3]);
            v12 = _mm_shuffle_ps::<147>(d1, v13);
            v03 = _mm_shuffle_ps::<123>(mt[2], mt[2]);
            v13 = _mm_shuffle_ps::<38>(d1, v13);

            c0 = _mm_sub_ps(c0, _mm_mul_ps(v00, v10));
            c2 = _mm_sub_ps(c2, _mm_mul_ps(v01, v11));
            c4 = _mm_sub_ps(c4, _mm_mul_ps(v02, v12));
            c6 = _mm_sub_ps(c6, _mm_mul_ps(v03, v13));

            v00 = _mm_shuffle_ps::<51>(mt[1], mt[1]);

            v10 = _mm_shuffle_ps::<74>(d0, d2);
            v10 = _mm_shuffle_ps::<44>(v10, v10);
            v01 = _mm_shuffle_ps::<141>(mt[0], mt[0]);

            v11 = _mm_shuffle_ps::<76>(d0, d2);
            v11 = _mm_shuffle_ps::<147>(v11, v11);
            v02 = _mm_shuffle_ps::<51>(mt[3], mt[3]);

            v12 = _mm_shuffle_ps::<234>(d1, d2);
            v12 = _mm_shuffle_ps::<44>(v12, v12);
            v03 = _mm_shuffle_ps::<141>(mt[2], mt[2]);

            v13 = _mm_shuffle_ps::<236>(d1, d2);
            v13 = _mm_shuffle_ps::<147>(v13, v13);

            v00 = _mm_mul_ps(v00, v10);
            v01 = _mm_mul_ps(v01, v11);
            v02 = _mm_mul_ps(v02, v12);
            v03 = _mm_mul_ps(v03, v13);
            let mut c1 = _mm_sub_ps(c0, v00);
            c0 = _mm_add_ps(c0, v00);
            let mut c3 = _mm_add_ps(c2, v01);
            c2 = _mm_sub_ps(c2, v01);
            let mut c5 = _mm_sub_ps(c4, v02);
            c4 = _mm_add_ps(c4, v02);
            let mut c7 = _mm_add_ps(c6, v03);
            c6 = _mm_sub_ps(c6, v03);

            c0 = _mm_shuffle_ps::<216>(c0, c1);
            c2 = _mm_shuffle_ps::<216>(c2, c3);
            c4 = _mm_shuffle_ps::<216>(c4, c5);
            c6 = _mm_shuffle_ps::<216>(c6, c7);
            c0 = _mm_shuffle_ps::<216>(c0, c0);
            c2 = _mm_shuffle_ps::<216>(c2, c2);
            c4 = _mm_shuffle_ps::<216>(c4, c4);
            c6 = _mm_shuffle_ps::<216>(c6, c6);

            let mut v_temp = dot4_reference(c0, mt[0]);
            let determinant = _mm_cvtss_f32(v_temp);
            v_temp = _mm_div_ps(_mm_set1_ps(1.0), v_temp);
            let mut result_rows = [_mm_setzero_ps(); 4];
            result_rows[0] = _mm_mul_ps(c0, v_temp);
            result_rows[1] = _mm_mul_ps(c2, v_temp);
            result_rows[2] = _mm_mul_ps(c4, v_temp);
            result_rows[3] = _mm_mul_ps(c6, v_temp);
            let mut out = [0.; 16];
            for i in 0..4 {
                _mm_storeu_ps(out.as_mut_ptr().add(i * 4), result_rows[i]);
            }
            return (out, determinant);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checked_reference_preserves_signed_zeros_and_rejects_invalid_matrices() {
        let identity = [
            1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.,
        ];
        if !cfg!(all(
            target_arch = "x86_64",
            target_feature = "sse2",
            not(any(
                target_feature = "avx",
                target_feature = "avx2",
                target_feature = "fma"
            ))
        )) {
            assert!(
                inverse_checked(&identity)
                    .unwrap_err()
                    .to_string()
                    .contains("no fallback")
            );
            return;
        }
        let result = inverse_checked(&identity).unwrap();
        assert_eq!(result.map(f32::to_bits), identity.map(f32::to_bits));
        let negative = [
            -2., 0., 0., 0., 0., 3., 0., 0., 0., 0., 4., 0., 1., 2., -3., 1.,
        ];
        let result = inverse_checked(&negative).unwrap();
        assert_eq!(result[3].to_bits(), 0x80000000);
        assert_eq!(result[11].to_bits(), 0x80000000);
        assert!(inverse_checked(&[0.; 16]).is_err());
        for i in 0..16 {
            for v in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
                let mut bad = identity;
                bad[i] = v;
                assert!(inverse_checked(&bad).is_err());
            }
        }
        let mut overflow = identity;
        overflow[0] = f32::from_bits(1);
        assert!(inverse_checked(&overflow).is_err());
    }

    #[test]
    #[ignore = "explicit retained independent official CPU outputs; no committed binary fixtures"]
    fn production_reference_matches_independent_official_words() {
        let root = std::path::PathBuf::from(
            std::env::var_os("D2R_BACKGROUND_INVERSE_FIXTURES").expect("pinned private fixtures"),
        );
        let input = std::fs::read(root.join("matrices.bin")).unwrap();
        let expected = std::fs::read(root.join("native-sse-results.bin")).unwrap();
        assert_eq!(input.len(), 516);
        assert_eq!(expected.len(), 548);
        assert_eq!(
            crate::background_scene_inputs::hash(&input),
            "37ba301f618ef058c678864bf27e72ea1bb175fec76f616a33d92de71ff5b609"
        );
        assert_eq!(
            crate::background_scene_inputs::hash(&expected),
            "658938022625e2bb6f68a25f04458fbcb4c8a60e0941063f87cadba480d74049"
        );
        assert_eq!(u32::from_le_bytes(input[..4].try_into().unwrap()), 8);
        assert_eq!(u32::from_le_bytes(expected[..4].try_into().unwrap()), 8);
        for i in 0..8 {
            let matrix = std::array::from_fn(|j| {
                f32::from_le_bytes(
                    input[4 + i * 64 + j * 4..8 + i * 64 + j * 4]
                        .try_into()
                        .unwrap(),
                )
            });
            let actual = inverse_checked(&matrix).unwrap();
            let words: [u32; 16] = std::array::from_fn(|j| {
                u32::from_le_bytes(
                    expected[8 + i * 68 + j * 4..12 + i * 68 + j * 4]
                        .try_into()
                        .unwrap(),
                )
            });
            assert_eq!(
                actual.map(f32::to_bits),
                words,
                "independent official SSE matrix{i}"
            );
            if i == 0 {
                assert_eq!(actual[7].to_bits(), 0x80000000);
            }
            if i == 3 {
                assert_eq!(
                    actual.iter().filter(|v| v.to_bits() == 0x80000000).count(),
                    9
                );
            }
        }
    }
}
