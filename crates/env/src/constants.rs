//! Physical and spacecraft reference constants with explicit provenance tags.
//!
//! Every constant is tagged `PRIMARY-SOURCED`, `DERIVED`, or `ESTIMATE` per the
//! SpaceBench v2 provenance discipline (`NASA-STD-7009B` Input Pedigree).
//! Restricted documents (such as `SSP 50808`) are never cited or used.

use spacebench_core::Mat3;

/// PRIMARY-SOURCED. Earth standard gravitational parameter `GM` (m^3/s^2).
/// Source: NASA GSFC / NGA EGM96 & WGS 84 (NGA.STND.0036_1.0.0_WGS84, Table 3.2;
/// EGM96 https://cddis.nasa.gov/926/egm96/egm96.html).
/// Quote: "GM = 3986004.415e8 m^3/s^2" (EGM96/EGM2008 tide-free constant).
pub const MU_EARTH_M3_S2: f64 = 3.986_004_415e14;

/// PRIMARY-SOURCED. Earth equatorial reference radius `R_E` for EGM96/EGM2008
/// spherical harmonics (m).
/// Source: NASA GSFC / NGA EGM96 (https://cddis.nasa.gov/926/egm96/egm96.html).
/// Quote: "a = 6378136.3 m".
pub const R_EARTH_EGM_M: f64 = 6_378_136.3;

/// PRIMARY-SOURCED. WGS 84 Earth semi-major axis (equatorial radius, m).
/// Source: NGA WGS 84 (NGA.STND.0036_1.0.0_WGS84, Table 3.1).
/// Quote: "a = 6378137.0 m".
pub const R_EARTH_WGS84_M: f64 = 6_378_137.0;

/// PRIMARY-SOURCED. WGS 84 Earth flattening `f = 1 / 298.257223563`.
/// Source: NGA WGS 84 (NGA.STND.0036_1.0.0_WGS84, Table 3.1).
pub const EARTH_FLATTENING_WGS84: f64 = 1.0 / 298.257_223_563;

/// PRIMARY-SOURCED. Earth sidereal rotation rate `omega_E` (rad/s).
/// Source: NGA WGS 84 (NGA.STND.0036_1.0.0_WGS84, Table 3.2).
/// Quote: "omega = 7.2921150e-5 rad/s".
pub const OMEGA_EARTH_RAD_S: f64 = 7.292_115_0e-5;

/// DERIVED from PRIMARY-SOURCED EGM96 normalized `Cbar_2,0 = -0.484165371736e-3`
/// via `J2 = -sqrt(5) * Cbar_2,0`.
/// Source: NASA GSFC / NGA EGM96 (https://cddis.nasa.gov/926/egm96/egm96.html).
pub const J2_EARTH: f64 = 1.082_626_683_553_15e-3;

/// DERIVED from PRIMARY-SOURCED EGM96 normalized `Cbar_3,0 = +0.957254173792e-6`
/// via `J3 = -sqrt(7) * Cbar_3,0`.
/// Source: NASA GSFC / NGA EGM96 (https://cddis.nasa.gov/926/egm96/egm96.html).
pub const J3_EARTH: f64 = -2.532_656_485_332_24e-6;

/// DERIVED from PRIMARY-SOURCED EGM96 normalized `Cbar_4,0 = +0.539873863789e-6`
/// via `J4 = -sqrt(9) * Cbar_4,0`.
/// Source: NASA GSFC / NGA EGM96 (https://cddis.nasa.gov/926/egm96/egm96.html).
pub const J4_EARTH: f64 = -1.619_621_591_367e-6;

/// PRIMARY-SOURCED. Total Solar Irradiance (AM0) at 1 AU (W/m^2).
/// Source: Kopp & Lean (2011), Geophysical Research Letters 38, L01706
/// (https://agupubs.onlinelibrary.wiley.com/doi/10.1029/2010GL045777).
/// Quote: "The most accurate value of total solar irradiance during the 2008
/// solar minimum period is 1360.8 +/- 0.5 W m^-2" (canonical 1361 W/m^2).
pub const SOLAR_IRRADIANCE_1AU_W_M2: f64 = 1_361.0;

/// PRIMARY-SOURCED. Speed of light in vacuum (m/s, exact SI definition).
/// Source: BIPM SI Brochure 9th ed. (https://www.bipm.org/en/publications/si-brochure).
pub const SPEED_OF_LIGHT_M_S: f64 = 299_792_458.0;

/// DERIVED. Solar radiation pressure at 1 AU: `S0 / c` (N/m^2).
pub const SOLAR_RADIATION_PRESSURE_1AU_N_M2: f64 =
    SOLAR_IRRADIANCE_1AU_W_M2 / SPEED_OF_LIGHT_M_S;

/// PRIMARY-SOURCED. Mean solar radius (m).
/// Source: IAU 2015 Resolution B3 nominal solar radius (https://www.iau.org/).
/// Quote: "R_sun^N = 6.957e8 m".
pub const R_SUN_M: f64 = 6.957e8;

/// PRIMARY-SOURCED. Astronomical unit (m, exact IAU 2012 Resolution B2).
/// Source: IAU 2012 Resolution B2 (https://www.iau.org/).
/// Quote: "1 au = 149 597 870 700 m".
pub const ASTRONOMICAL_UNIT_M: f64 = 149_597_870_700.0;

/// PRIMARY-SOURCED. NASA ISS OEM reference mass (kg).
/// Source: NASA/JSC/FOD/TOPO live ephemeris
/// https://nasa-public-data.s3.amazonaws.com/iss-coords/current/ISS_OEM/ISS.OEM_J2K_EPH.txt
/// (CREATION_DATE = 2026-12-04T21:27:28.622).
/// Quote: "COMMENT MASS=477610.00".
pub const ISS_OEM_MASS_KG: f64 = 477_610.0;

/// PRIMARY-SOURCED. NASA ISS OEM reference aerodynamic drag area (m^2).
/// Source: NASA/JSC/FOD/TOPO live ephemeris ISS.OEM_J2K_EPH.txt (2026-12-04).
/// Quote: "COMMENT DRAG_AREA=1378.30".
pub const ISS_OEM_DRAG_AREA_M2: f64 = 1_378.30;

/// PRIMARY-SOURCED. NASA ISS OEM reference drag coefficient (dimensionless).
/// Source: NASA/JSC/FOD/TOPO live ephemeris ISS.OEM_J2K_EPH.txt (2026-12-04).
/// Quote: "COMMENT DRAG_COEFF=1.70".
pub const ISS_OEM_DRAG_COEFF: f64 = 1.70;

/// DERIVED. ISS ballistic parameter `Cd * A / m` from NASA OEM header (m^2/kg).
pub const ISS_OEM_BALLISTIC_COEFF_M2_KG: f64 =
    ISS_OEM_DRAG_COEFF * ISS_OEM_DRAG_AREA_M2 / ISS_OEM_MASS_KG;

/// ESTIMATE. ISS effective SRP cross-sectional area (m^2) for bounding SRP sensitivity.
/// Note: NASA ISS OEM sets `SOLAR_RAD_AREA=0.00` in its operational propagation.
pub const ESTIMATE_ISS_SRP_AREA_M2: f64 = 2_500.0;

/// ESTIMATE. ISS effective SRP reflectivity coefficient `Cr` (dimensionless, in [1, 2]).
pub const ESTIMATE_ISS_SRP_CR: f64 = 1.3;

/// ESTIMATE. ISS principal inertia tensor (kg m^2) in LVLH-aligned station frame,
/// order-of-magnitude assembly-complete public literature range (not proprietary flight data).
/// Source context: public NASA ISS mass properties scale (~1e8 kg m^2; NTRS 19940019976).
pub const ESTIMATE_ISS_INERTIA_KG_M2: Mat3 = [
    [1.30e8, 0.0, 0.0],
    [0.0, 1.05e8, 0.0],
    [0.0, 0.0, 2.10e8],
];

/// ESTIMATE. Dragon-class visiting vehicle reference mass (kg), matching `DESIGN.md`
/// and IDSS Rev F 10-15 t design class. Not a verified SpaceX Crew Dragon mass.
pub const ESTIMATE_DRAGON_MASS_KG: f64 = 12_000.0;

/// DERIVED/ESTIMATE. Dragon-class cross-sectional drag area (m^2), derived from
/// SpaceX Dragon 4.0 m diameter (`pi * 2.0^2 = 12.566 m^2`, https://www.spacex.com/vehicles/dragon).
pub const ESTIMATE_DRAGON_DRAG_AREA_M2: f64 = 12.566_370_614_359_172;

/// ESTIMATE. Dragon-class free-molecular-flow drag coefficient `Cd` in LEO.
pub const ESTIMATE_DRAGON_DRAG_COEFF: f64 = 2.2;

/// DERIVED/ESTIMATE. Dragon-class ballistic parameter `Cd * A / m` (m^2/kg).
pub const ESTIMATE_DRAGON_BALLISTIC_COEFF_M2_KG: f64 =
    ESTIMATE_DRAGON_DRAG_COEFF * ESTIMATE_DRAGON_DRAG_AREA_M2 / ESTIMATE_DRAGON_MASS_KG;

/// ESTIMATE. Dragon-class SRP effective area (m^2), accounting for trunk/capsule side profile.
pub const ESTIMATE_DRAGON_SRP_AREA_M2: f64 = 18.0;

/// ESTIMATE. Dragon-class SRP reflectivity coefficient `Cr` (dimensionless).
pub const ESTIMATE_DRAGON_SRP_CR: f64 = 1.35;

/// ESTIMATE. Dragon-class principal inertia tensor (kg m^2), matching `spacebench-core`
/// IDSS Rev F design envelope (`Ixx = 28,000`, `Iyy = Izz = 55,000`).
pub const ESTIMATE_DRAGON_INERTIA_KG_M2: Mat3 = [
    [28_000.0, 0.0, 0.0],
    [0.0, 55_000.0, 0.0],
    [0.0, 0.0, 55_000.0],
];

/// PRIMARY-SOURCED. Nominal Draco thruster vacuum thrust (N).
/// Source: SpaceX Dragon page (https://www.spacex.com/vehicles/dragon) and
/// NASA-hosted SpaceX CRS-6 press kit (cited in `DESIGN.md` section 4.1).
/// Quote: "16 Draco thrusters ... generating 90 pounds of force in the vacuum of space" (~400 N).
pub const DRACO_THRUST_VAC_N: f64 = 400.0;

/// ESTIMATE. Minimum thruster on-time (s), matching `DESIGN.md` section 4.4
/// (Madonna et al., Aerospace 2025, 12(8):708: `0.035 s` = 7 ticks at `DT = 0.005 s`).
pub const ESTIMATE_DRACO_MIN_ON_TIME_S: f64 = 0.035;

/// DERIVED/ESTIMATE. Draco minimum impulse bit (N s) = `400 N * 0.035 s = 14.0 N s`.
pub const ESTIMATE_DRACO_MIB_N_S: f64 = DRACO_THRUST_VAC_N * ESTIMATE_DRACO_MIN_ON_TIME_S;

/// ESTIMATE. Draco vacuum specific impulse `Isp` (s) for hypergolic MMH/NTO RCS.
/// Not published on SpaceX's Dragon page; typical bipropellant MMH/NTO RCS range is 290-305 s.
pub const ESTIMATE_DRACO_ISP_S: f64 = 300.0;

/// PRIMARY-SOURCED. Standard gravity `g0` (m/s^2, exact SI / CGPM 1901).
pub const G0_M_S2: f64 = 9.806_65;

/// DERIVED. Seconds per sidereal / solar day (86,400 s).
pub const SECONDS_PER_DAY: f64 = 86_400.0;
