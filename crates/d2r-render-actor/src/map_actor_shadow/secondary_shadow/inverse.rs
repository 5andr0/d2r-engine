//! Authored scalar translation of frozen951's independently checked ordered
//! inverse recipe. No generic inverse, reassociation, FMA or executable bytes.
//! Formula provenance: inverse_order951.py SHA256 3cf050a22a24612b105032b735cd0445035047e963e300896a246f3dc1e532d0.
use super::{FitError, Rows};
fn bxor(a: f32, b: f32) -> f32 {
    f32::from_bits(a.to_bits() ^ b.to_bits())
}
#[allow(unused_variables)]
pub(super) fn inverse(matrix: &Rows) -> Result<Rows, FitError> {
    let a: [f32; 16] = std::array::from_fn(|i| matrix[i / 4][i % 4]);
    if a.iter().any(|x| !x.is_finite()) {
        return Err(FitError::NonFiniteArithmetic);
    }
    let v0: f32 = a[5] * a[10];
    let v1: f32 = a[7] * a[10];
    let v2: f32 = a[6] * a[9];
    let v3: f32 = a[7] * a[9];
    let v4: f32 = v0 * a[15];
    let v5: f32 = v3 * a[14];
    let v6: f32 = a[5] * a[11];
    let v7: f32 = a[6] * a[11];
    let v8: f32 = v7 * a[13];
    let v9: f32 = v8 + v4;
    let v10: f32 = v1 * a[13];
    let v11: f32 = v9 + v5;
    let v12: f32 = v2 * a[15];
    let v13: f32 = v11 - v10;
    let v14: f32 = v6 * a[14];
    let v15: f32 = v13 - v12;
    let v16: f32 = v15 - v14;
    let v17: f32 = a[2] * a[11];
    let v18: f32 = a[1] * a[10];
    let v19: f32 = v18 * a[15];
    let v20: f32 = a[3] * a[9];
    let v21: f32 = a[2] * a[9];
    let v22: f32 = a[3] * a[10];
    let v23: f32 = a[1] * a[11];
    let v24: f32 = v17 * a[13];
    let v25: f32 = v20 * a[14];
    let v26: f32 = v24 + v19;
    let v27: f32 = v22 * a[13];
    let v28: f32 = v26 + v25;
    let v29: f32 = v21 * a[15];
    let v30: f32 = a[2] * a[7];
    let v31: f32 = v28 - v27;
    let v32: f32 = a[3] * a[6];
    let v33: f32 = v23 * a[14];
    let v34: f32 = v31 - v29;
    let v35: f32 = v34 - v33;
    let v36: f32 = a[1] * a[6];
    let v37: f32 = bxor(v35, f32::from_bits(0x80000000));
    let v38: f32 = bxor(a[2], f32::from_bits(0x80000000));
    let v39: f32 = bxor(a[2], f32::from_bits(0x80000000));
    let v40: f32 = bxor(a[2], f32::from_bits(0x80000000));
    let v41: f32 = a[2] * a[5];
    let v42: f32 = a[3] * a[5];
    let v43: f32 = v36 * a[15];
    let v44: f32 = v42 * a[14];
    let v45: f32 = v30 * a[13];
    let v46: f32 = a[1] * a[7];
    let v47: f32 = v45 + v43;
    let v48: f32 = v32 * a[13];
    let v49: f32 = v47 + v44;
    let v50: f32 = v41 * a[15];
    let v51: f32 = v49 - v48;
    let v52: f32 = v46 * a[14];
    let v53: f32 = v30 * a[9];
    let v54: f32 = v51 - v50;
    let v55: f32 = v42 * a[10];
    let v56: f32 = v54 - v52;
    let v57: f32 = v36 * a[11];
    let v58: f32 = v53 + v57;
    let v59: f32 = v32 * a[9];
    let v60: f32 = v58 + v55;
    let v61: f32 = v41 * a[11];
    let v62: f32 = v60 - v59;
    let v63: f32 = v62 - v61;
    let v64: f32 = v46 * a[10];
    let v65: f32 = v63 - v64;
    let v66: f32 = a[4] * a[10];
    let v67: f32 = bxor(v65, f32::from_bits(0x80000000));
    let v68: f32 = bxor(a[2], f32::from_bits(0x80000000));
    let v69: f32 = bxor(a[2], f32::from_bits(0x80000000));
    let v70: f32 = bxor(a[2], f32::from_bits(0x80000000));
    let v71: f32 = v66 * a[15];
    let v72: f32 = a[8] * a[6];
    let v73: f32 = v7 * a[12];
    let v74: f32 = v1 * a[12];
    let v75: f32 = v71 + v73;
    let v76: f32 = a[8] * a[7];
    let v77: f32 = a[4] * a[11];
    let v78: f32 = a[8] * a[2];
    let v79: f32 = v76 * a[14];
    let v80: f32 = v75 + v79;
    let v81: f32 = v72 * a[15];
    let v82: f32 = v77 * a[14];
    let v83: f32 = v80 - v74;
    let v84: f32 = a[0] * a[11];
    let v85: f32 = a[8] * a[3];
    let v86: f32 = v83 - v81;
    let v87: f32 = a[0] * a[10];
    let v88: f32 = v87 * a[15];
    let v89: f32 = v86 - v82;
    let v90: f32 = v17 * a[12];
    let v91: f32 = v22 * a[12];
    let v92: f32 = bxor(v89, f32::from_bits(0x80000000));
    let v93: f32 = bxor(a[5], f32::from_bits(0x80000000));
    let v94: f32 = bxor(a[6], f32::from_bits(0x80000000));
    let v95: f32 = bxor(a[7], f32::from_bits(0x80000000));
    let v96: f32 = v88 + v90;
    let v97: f32 = v85 * a[14];
    let v98: f32 = v84 * a[14];
    let v99: f32 = v96 + v97;
    let v100: f32 = a[4] * a[3];
    let v101: f32 = a[0] * a[7];
    let v102: f32 = v78 * a[15];
    let v103: f32 = v99 - v91;
    let v104: f32 = a[4] * a[2];
    let v105: f32 = v103 - v102;
    let v106: f32 = a[0] * a[6];
    let v107: f32 = v105 - v98;
    let v108: f32 = v106 * a[15];
    let v109: f32 = v30 * a[12];
    let v110: f32 = v30 * a[8];
    let v111: f32 = v108 + v109;
    let v112: f32 = v85 * a[13];
    let v113: f32 = v32 * a[12];
    let v114: f32 = v100 * a[14];
    let v115: f32 = v32 * a[8];
    let v116: f32 = v111 + v114;
    let v117: f32 = v104 * a[15];
    let v118: f32 = v116 - v113;
    let v119: f32 = v101 * a[14];
    let v120: f32 = v118 - v117;
    let v121: f32 = v100 * a[10];
    let v122: f32 = v120 - v119;
    let v123: f32 = v106 * a[11];
    let v124: f32 = bxor(v122, f32::from_bits(0x80000000));
    let v125: f32 = bxor(a[1], f32::from_bits(0x80000000));
    let v126: f32 = bxor(a[2], f32::from_bits(0x80000000));
    let v127: f32 = bxor(a[3], f32::from_bits(0x80000000));
    let v128: f32 = v110 + v123;
    let v129: f32 = v104 * a[11];
    let v130: f32 = v128 + v121;
    let v131: f32 = v101 * a[10];
    let v132: f32 = a[8] * a[5];
    let v133: f32 = v130 - v115;
    let v134: f32 = a[4] * a[9];
    let v135: f32 = v133 - v129;
    let v136: f32 = v6 * a[12];
    let v137: f32 = v135 - v131;
    let v138: f32 = v76 * a[13];
    let v139: f32 = v77 * a[13];
    let v140: f32 = v134 * a[15];
    let v141: f32 = v140 + v136;
    let v142: f32 = v3 * a[12];
    let v143: f32 = v141 + v138;
    let v144: f32 = a[8] * a[1];
    let v145: f32 = v143 - v142;
    let v146: f32 = v132 * a[15];
    let v147: f32 = v145 - v146;
    let v148: f32 = v23 * a[12];
    let v149: f32 = v147 - v139;
    let v150: f32 = a[0] * a[9];
    let v151: f32 = v150 * a[15];
    let v152: f32 = v151 + v148;
    let v153: f32 = v20 * a[12];
    let v154: f32 = v152 + v112;
    let v155: f32 = v84 * a[13];
    let v156: f32 = v154 - v153;
    let v157: f32 = v144 * a[15];
    let v158: f32 = v156 - v157;
    let v159: f32 = v158 - v155;
    let v160: f32 = a[0] * a[5];
    let v161: f32 = bxor(v159, f32::from_bits(0x80000000));
    let v162: f32 = bxor(a[1], f32::from_bits(0x80000000));
    let v163: f32 = bxor(a[2], f32::from_bits(0x80000000));
    let v164: f32 = bxor(a[3], f32::from_bits(0x80000000));
    let v165: f32 = a[4] * a[1];
    let v166: f32 = v100 * a[9];
    let v167: f32 = v100 * a[13];
    let v168: f32 = v46 * a[12];
    let v169: f32 = v46 * a[8];
    let v170: f32 = v160 * a[15];
    let v171: f32 = v170 + v168;
    let v172: f32 = v42 * a[8];
    let v173: f32 = v42 * a[12];
    let v174: f32 = v171 + v167;
    let v175: f32 = v165 * a[15];
    let v176: f32 = v174 - v173;
    let v177: f32 = v78 * a[13];
    let v178: f32 = v101 * a[9];
    let v179: f32 = v101 * a[13];
    let v180: f32 = v176 - v175;
    let v181: f32 = v180 - v179;
    let v182: f32 = v160 * a[11];
    let v183: f32 = v169 + v182;
    let v184: f32 = v165 * a[11];
    let v185: f32 = v183 + v166;
    let v186: f32 = v2 * a[12];
    let v187: f32 = v185 - v172;
    let v188: f32 = v187 - v184;
    let v189: f32 = v0 * a[12];
    let v190: f32 = v188 - v178;
    let v191: f32 = bxor(v190, f32::from_bits(0x80000000));
    let v192: f32 = bxor(f32::from_bits(0), f32::from_bits(0));
    let v193: f32 = bxor(f32::from_bits(0), f32::from_bits(0));
    let v194: f32 = bxor(f32::from_bits(0), f32::from_bits(0));
    let v195: f32 = v134 * a[14];
    let v196: f32 = v150 * a[14];
    let v197: f32 = v195 + v189;
    let v198: f32 = v132 * a[14];
    let v199: f32 = v72 * a[13];
    let v200: f32 = v144 * a[14];
    let v201: f32 = v197 + v199;
    let v202: f32 = v66 * a[13];
    let v203: f32 = v201 - v186;
    let v204: f32 = v203 - v198;
    let v205: f32 = v204 - v202;
    let v206: f32 = v18 * a[12];
    let v207: f32 = v196 + v206;
    let v208: f32 = bxor(v205, f32::from_bits(0x80000000));
    let v209: f32 = bxor(a[5], f32::from_bits(0));
    let v210: f32 = bxor(a[6], f32::from_bits(0));
    let v211: f32 = bxor(a[7], f32::from_bits(0));
    let v212: f32 = v21 * a[12];
    let v213: f32 = v207 + v177;
    let v214: f32 = v213 - v212;
    let v215: f32 = v214 - v200;
    let v216: f32 = v87 * a[13];
    let v217: f32 = v160 * a[14];
    let v218: f32 = v215 - v216;
    let v219: f32 = v104 * a[13];
    let v220: f32 = v36 * a[12];
    let v221: f32 = v217 + v220;
    let v222: f32 = v41 * a[12];
    let v223: f32 = v221 + v219;
    let v224: f32 = v165 * a[14];
    let v225: f32 = v223 - v222;
    let v226: f32 = v106 * a[13];
    let v227: f32 = v225 - v224;
    let v228: f32 = v160 * a[10];
    let v229: f32 = v165 * a[10];
    let v230: f32 = v227 - v226;
    let v231: f32 = v106 * a[9];
    let v232: f32 = v104 * a[9];
    let v233: f32 = bxor(v230, f32::from_bits(0x80000000));
    let v234: f32 = bxor(a[1], f32::from_bits(0));
    let v235: f32 = bxor(a[2], f32::from_bits(0));
    let v236: f32 = bxor(a[3], f32::from_bits(0));
    let v237: f32 = v36 * a[8];
    let v238: f32 = v41 * a[8];
    let v239: f32 = v237 + v228;
    let v240: f32 = v239 + v232;
    let v241: f32 = v240 - v238;
    let v242: f32 = v241 - v229;
    let v243: f32 = v242 - v231;
    let v244: f32 = a[8] * a[7];
    let v245: f32 = a[5] * a[10];
    let v246: f32 = a[7] * a[10];
    let v247: f32 = a[4] * a[10];
    let v248: f32 = a[8] * a[5];
    let v249: f32 = a[6] * a[11];
    let v250: f32 = a[5] * a[11];
    let v251: f32 = a[7] * a[9];
    let v252: f32 = a[6] * a[9];
    let v253: f32 = a[8] * a[6];
    let v254: f32 = a[4] * a[9];
    let v255: f32 = a[4] * a[11];
    let v256: f32 = v249 * a[12];
    let v257: f32 = v245 * a[15];
    let v258: f32 = v249 * a[13];
    let v259: f32 = v251 * a[14];
    let v260: f32 = v258 + v257;
    let v261: f32 = v246 * a[13];
    let v262: f32 = v260 + v259;
    let v263: f32 = v252 * a[15];
    let v264: f32 = v262 - v261;
    let v265: f32 = v250 * a[14];
    let v266: f32 = v264 - v263;
    let v267: f32 = v244 * a[14];
    let v268: f32 = v266 - v265;
    let v269: f32 = v247 * a[15];
    let v270: f32 = v268 * a[0];
    let v271: f32 = v256 + v269;
    let v272: f32 = v246 * a[12];
    let v273: f32 = v271 + v267;
    let v274: f32 = v244 * a[13];
    let v275: f32 = v253 * a[15];
    let v276: f32 = v273 - v272;
    let v277: f32 = v255 * a[14];
    let v278: f32 = v250 * a[12];
    let v279: f32 = v276 - v275;
    let v280: f32 = v245 * a[12];
    let v281: f32 = v251 * a[12];
    let v282: f32 = v252 * a[12];
    let v283: f32 = v279 - v277;
    let v284: f32 = v253 * a[13];
    let v285: f32 = v247 * a[13];
    let v286: f32 = v283 * a[1];
    let v287: f32 = v254 * a[15];
    let v288: f32 = v270 - v286;
    let v289: f32 = v254 * a[14];
    let v290: f32 = v278 + v287;
    let v291: f32 = v255 * a[13];
    let v292: f32 = v280 + v289;
    let v293: f32 = v290 + v274;
    let v294: f32 = v292 + v284;
    let v295: f32 = v248 * a[14];
    let v296: f32 = v248 * a[15];
    let v297: f32 = v293 - v281;
    let v298: f32 = v294 - v282;
    let v299: f32 = v297 - v296;
    let v300: f32 = v298 - v295;
    let v301: f32 = v299 - v291;
    let v302: f32 = v300 - v285;
    let v303: f32 = v301 * a[2];
    let v304: f32 = v302 * a[3];
    let v305: f32 = v288 + v303;
    let v306: f32 = v305 - v304;
    if v306 == 0. {
        return Err(FitError::SingularInverse);
    }
    if [
        v0, v1, v2, v3, v4, v5, v6, v7, v8, v9, v10, v11, v12, v13, v14, v15, v16, v17, v18, v19,
        v20, v21, v22, v23, v24, v25, v26, v27, v28, v29, v30, v31, v32, v33, v34, v35, v36, v37,
        v38, v39, v40, v41, v42, v43, v44, v45, v46, v47, v48, v49, v50, v51, v52, v53, v54, v55,
        v56, v57, v58, v59, v60, v61, v62, v63, v64, v65, v66, v67, v68, v69, v70, v71, v72, v73,
        v74, v75, v76, v77, v78, v79, v80, v81, v82, v83, v84, v85, v86, v87, v88, v89, v90, v91,
        v92, v93, v94, v95, v96, v97, v98, v99, v100, v101, v102, v103, v104, v105, v106, v107,
        v108, v109, v110, v111, v112, v113, v114, v115, v116, v117, v118, v119, v120, v121, v122,
        v123, v124, v125, v126, v127, v128, v129, v130, v131, v132, v133, v134, v135, v136, v137,
        v138, v139, v140, v141, v142, v143, v144, v145, v146, v147, v148, v149, v150, v151, v152,
        v153, v154, v155, v156, v157, v158, v159, v160, v161, v162, v163, v164, v165, v166, v167,
        v168, v169, v170, v171, v172, v173, v174, v175, v176, v177, v178, v179, v180, v181, v182,
        v183, v184, v185, v186, v187, v188, v189, v190, v191, v192, v193, v194, v195, v196, v197,
        v198, v199, v200, v201, v202, v203, v204, v205, v206, v207, v208, v209, v210, v211, v212,
        v213, v214, v215, v216, v217, v218, v219, v220, v221, v222, v223, v224, v225, v226, v227,
        v228, v229, v230, v231, v232, v233, v234, v235, v236, v237, v238, v239, v240, v241, v242,
        v243, v244, v245, v246, v247, v248, v249, v250, v251, v252, v253, v254, v255, v256, v257,
        v258, v259, v260, v261, v262, v263, v264, v265, v266, v267, v268, v269, v270, v271, v272,
        v273, v274, v275, v276, v277, v278, v279, v280, v281, v282, v283, v284, v285, v286, v287,
        v288, v289, v290, v291, v292, v293, v294, v295, v296, v297, v298, v299, v300, v301, v302,
        v303, v304, v305, v306,
    ]
    .iter()
    .any(|x| !x.is_finite())
    {
        return Err(FitError::NonFiniteArithmetic);
    }
    let v307: f32 = f32::from_bits(0x3f800000) / v306;
    let v308: f32 = v307 * v16;
    let v309: f32 = v307 * v37;
    let v310: f32 = v307 * v56;
    let v311: f32 = v307 * v67;
    let v312: f32 = v307 * v92;
    let v313: f32 = v307 * v107;
    let v314: f32 = v307 * v124;
    let v315: f32 = v307 * v137;
    let v316: f32 = v307 * v149;
    let v317: f32 = v307 * v161;
    let v318: f32 = v307 * v181;
    let v319: f32 = v307 * v191;
    let v320: f32 = v307 * v208;
    let v321: f32 = v307 * v218;
    let v322: f32 = v307 * v233;
    let v323: f32 = v307 * v243;
    let result = [
        v308, v309, v310, v311, v312, v313, v314, v315, v316, v317, v318, v319, v320, v321, v322,
        v323,
    ];
    if !v307.is_finite() || result.iter().any(|x| !x.is_finite()) {
        return Err(FitError::NonFiniteArithmetic);
    }
    Ok(std::array::from_fn(|i| {
        std::array::from_fn(|j| result[i * 4 + j])
    }))
}
