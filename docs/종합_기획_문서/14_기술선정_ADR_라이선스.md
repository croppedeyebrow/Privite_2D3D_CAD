# 의사결정 기록과 평가 기준

> 문서상태: **v2.2 결정 반영 · ADR-009 유지**  
> 문서버전: v2.2-draft (2026-11-28)  
> 문서목적: 의사결정 기록과 평가 기준
> 상위 결정: `18_참고구현_정렬_결정.md`

---

# 10. Architecture Decision Records(ADR) & Engineering Risk Gates

상태 기준: `PROPOSED`, `SPIKE`, `ACCEPTED`, `SUPERSEDED`. ADR-009(치수 배치)는 ACCEPTED이고 구현은 D3다. 2026-11-28에 ADR-002의 OCCT 우선 가설과 ADR-003의 unsafe 예외는 **SUPERSEDED**다. 현행 커널 경로는 ADR-010이다.

## ADR-001: B-Rep을 원본으로, Mesh를 캐시로

- **문제:** 3D 시각화 mesh와 정밀 솔리드 편집 구조가 상이함.
- **결정 제안:** Parametric Feature+Sketch가 source of truth, kernel B-Rep precise shape, tessellated mesh은 non-authoritative.
- **대안:** mesh-native modeling only(정밀 기계 CAD 설계 목적과 불일치).
- **검증:** 구멍 있는 부품 boolean, volume, STEP export, tessellation 품질, 재생성.
- **상태:** PROPOSED.

## ADR-002: OCCT C++ vs Truck pure Rust

| 평가 축 | OCCT | Truck | PoC 점수(미측정) |
|---|---|---|---|
| 정밀 B-Rep / STEP | 성숙한 지원 문서·도구 | Rust CAD B-Rep 지향 | 실제 fixture 테스트 필요 |
| Boolean/Fillet | 광범위 연산 제공 | 버전별 기능·경계 테스트 필요 | 미측정 |
| Windows 배포/빌드 | CMake/MSVC C++ bridge 비용 | Rust 중심 빌드 가능성 | 미측정 |
| Kernel crash 격리 | C++ 예외/포인터/프로세스 전략 필요 | Rust라도 logic panic/OOM 가능 | 미측정 |
| License | OCCT LGPL-2.1 + exception | Truck Apache-2.0 | 법무/notice 확인 필요 |
| Topology naming | OCAF/TNaming 역사 기반 기법 존재 | custom strategy 검증 필요 | 미측정 |

**상태:** SUPERSEDED (2026-11-28). OCCT 우선 PoC를 현행 순서로 열지 않는다. 순수 Rust 포트는 ADR-010. Truck·SolidCraft 커널 코드를 가져오지 않는다.

**필수 통과:** (1) C++/Rust ownership-safe interop (2) 판재+구멍 Boolean (3) STEP (4) fillet/edge mapping P1 가능성 (5) invalid input/crash handling (6) license packaging.

## ADR-003: Rust unsafe 정책 예외

- **결정:** `#![forbid(unsafe_code)]`를 워크스페이스 전체에서 유지한다. FFI 예외 크레이트는 만들지 않는다.
- **이유:** 현행 커널 경로가 순수 Rust이므로 unsafe 예외가 필요 없다.
- **상태:** SUPERSEDED된 “예외 허용” 제안 대신, 기존 금지 규칙을 ACCEPTED로 유지한다. 예외가 필요해지면 새 ADR을 연다.

## ADR-004: Sketch Solver

- **결정:** S1은 구속 종류를 줄인 소형 Rust 솔버로 시작한다. SolveSpace(GPLv3 계열) 라이브러리는 들이지 않는다.
- **PoC:** 일치·수평·수직·거리·반지름, fully/over/under, 실패 시 이전 스케치 유지.
- **상태:** ACCEPTED(방향). 수렴 품질은 S1 측정 항목으로 남아 있다.

## ADR-005: GUI egui + wgpu

- **결정 제안:** eframe/egui widget shell + `egui_wgpu` graphics integration and native wgpu 3D viewport. 기존 GUI 구조를 유지하고 scene renderer만 교체/확장.
- **검증:** wgpu/egui version compatibility, 3D depth/picking, DPI, device loss, integrated GPU performance.
- **대안:** OCCT viewer를 native HWND/Qt 등에 탑재(통합 난이도/배포 비용 비교). 이 방식은 MVP가 아니라 tradeoff contingency.
- **상태:** ACCEPTED(셸). egui/eframe 0.29는 `cad_app`에 연결되어 있다. wgpu 3D 뷰포트는 S3까지 PROPOSED다. OCCT 뷰어 임베드는 채택하지 않는다.

## ADR-006: Native Save vs STEP

- **결정 제안:** versioned own `.cadstudio` 프로젝트 포맷은 Feature+Sketch+History+Units+References 보존, STEP은 B-Rep interchange, STL/glTF은 mesh.
- **근거:** STEP을 열 수 있다는 사실은 원본 parametric design history가 재구성된다는 뜻이 아님.
- **검증:** version migration, STEP roundtrip, broken cache rebuild, crash durability.
- **상태:** ACCEPTED(원본 파일). 현행 확장자는 `.cadproj`다. STEP은 S4에서 어댑터가 승인될 때 교환 형식으로 붙인다. 파라메트릭 이력의 대체 저장이 아니다.

## ADR-007: 2D Drafting / Sketch Workbench 분리

- **결정 제안:** Drafting geometry(주석·시트·레이어)와 Sketch geometry(plane·constraints·feature link) 역할 구분.
- **이유:** 2D 벡터 그림과 3D parametrically driven sketch를 구별하지 않으면 의미·변경 규칙·undo 책임이 꼬임.
- **상태:** ACCEPTED. 제도 엔티티와 파트 스케치를 한 타입에 합치지 않는다.

## ADR-008: 병렬성/내장 GPU 대응

- **결정 제안:** UI 스레드와 모델 재계산을 나눈다. 솔리드 재계산은 단일 작업에서 직렬화한다.
- **예외:** read-only derived mesh/cache는 thread-safe proof가 있을 때 병렬화.
- **게이트:** UI responsiveness, kernel races, memory pressure, stale rendering selection.
- **상태:** PROPOSED.

## 현재 가장 높은 우선순위 기술 위험 Top 8

| 우선순위 | 위험 | 검증할 것 | 실패 시 대안 |
|---|---|---|---|
| 1 | 순수 Rust Extrude 품질 | S0 부피·박스 | 파트 범위를 사각 프로파일로 유지 |
| 2 | 스케치 solver 품질/라이선스 | constraint DOF, overconstraint, native ABI | solver 교체 / 지원 constraint 축소 |
| 3 | Topological naming | upstream edit references unchanged or flagged | face-selection follow-up을 P1로 격리 |
| 4 | Feature regeneration/Undo | failed operations transactional | last-valid snapshot/rollback 방식 단순화 |
| 5 | 저장 복구 | NTFS file lock/crash during overwrite | safe copy/backup + manual recovery |
| 6 | GPU 통합 및 메모리 | egui+wGPU adapter/perf integrated GPU | 낮은 품질 preset, cached redraw |
| 7 | STEP·DXF 지원 오해 | paid vs free modules / mapping capability | 독립 라이브러리/adapter, DXF 후순위 |
| 8 | 단일 개발자 구현 폭주 | minimal usable part workflow | R2 고정, R3+ 동결 |

## 소스 근거(공식/프로젝트 문서)

1. OCCT 개요 및 STEP/B-Rep 기능: https://occt3d.com/dev/doc/overview/html/index.html
2. OCCT LGPL exception: https://github.com/Open-Cascade-SAS/OCCT/blob/master/README.md
3. OCCT naming docs: https://www.occt3d.com/dev/doc/overview/html/occt_user_guides__ocaf.html
4. Rust Truck repository: https://github.com/ricosjp/truck
5. wgpu API: https://wgpu.rs/doc/wgpu/
6. egui_wgpu callback/integration: https://docs.rs/egui-wgpu/latest/egui_wgpu/
7. cxx bridge/ownership: https://cxx.rs/
8. SolveSpace solver licensing note: https://solvespace.github.io/solvespace-web/library.html
9. glTF 2.0 metallic-roughness: https://github.com/KhronosGroup/glTF/blob/main/specification/2.0/Specification.adoc

> 기술 문서는 2026-10-25 기준 참고. 최신 API/버전/라이선스는 구현·배포 직전에 고정 버전으로 재확인해야 합니다. 이 문서는 법률적 라이선스 판정서가 아닙니다.


## 엔지니어링 위험·승인 게이트

| 위험 | 검증 계획 | 사용 가능 판정 기준 |
|---|---|---|
| C++ CAD 커널 배포/라이선스 | Windows/MSVC + 클린 빌드·재배포 패키지 실험 | 의존성·고지·재현 빌드 충족 |
| Topological Naming | Feature 수정 뒤 면·모서리 재참조 fixture | 잘못된 참조는 조용히 사용하지 않고 불확실성 표시 |
| Sketch Solver 수렴 | Fully/under/conflicting cases, 수치 실패주입 | 상태·원인·복구 경로 표시 |
| 파일 손상/크래시 | truncate, IO error, power-loss 모델, recovery | 원본 보존과 복구 재현 |
| 내장 GPU/드라이버 | 실제 target Windows GPU에서 fallback test | 모드별 명확한 지원·오류 안내 |
| STEP 교환 정확도 | 독립 CAD에서 읽고 질량특성/BBox 비교 | 단위·형상·방향·폐합성 확인 |

주의: 위 항목은 **기술적 위험과 검증 목표**이며 현재 구현이 완료되었다는 의미가 아닙니다.

## ADR-010: 참고 구현의 계층을 채택하고 커널은 순수 Rust로 둔다

- **문제:** v2.1은 OCCT FFI를 기본 가설로 두었고, 명령은 GUI와 CLI가 각각 호출하는 서비스로만 적혀 있었다. 공개된 SolidCraft·CADCraft는 순수 Rust 계층과 하나의 명령 레지스트리로 데스크톱과 CLI를 묶는다.
- **결정:**
  1. 제도는 CADCraft형 계층(도면 DB, egui는 L5, 명령 레지스트리)을 따른다. AutoCAD 명령 이름·DWG·페이퍼스페이스 동등은 목표로 두지 않는다.
  2. 파트는 SolidCraft형 계층(스케치, 타임라인, 커널 트레이트, 메시는 캐시)을 따른다. 첫 커널 구현은 이 저장소의 순수 Rust다. 두 프로젝트의 코드는 가져오지 않는다.
  3. 실행 순서는 D0~D6 다음 S0~S5다. MCP·웹·플러그인은 S5 뒤다.
- **상태:** ACCEPTED (2026-11-28, 기획 방향). 구현 증거는 D1부터 쌓는다.

## ADR-009: 치수선 배치 규칙과 Dimension 스키마 v2

- **문제:** `cad_core::Dimension`은 `start`/`end`/`offset`/`kind`(Linear|Aligned)만 가진다. 여기서 치수선·인출선·화살표 좌표를 계산하려면 "Linear일 때 offset이 수평인지 수직인지"가 필요한데 이 규칙이 어느 문서에도 없었다. Phase 5는 GUI framework 미확정과 `Dimension`의 공차 필드 부재를 이유로 결정을 보류했고, 그 결과 도구 모음의 "치수" 버튼이 Phase 8까지 비활성으로 남았다. 보류 사유 두 가지는 모두 해소됐다 — GUI는 egui로 확정(ADR-005), `cad_tolerance`는 `ToleranceSpec`/`format_range_for_display`까지 완성.
- **결정:**
  1. `DimensionKind`를 `Linear`/`Aligned`에서 **`Horizontal`/`Vertical`/`Aligned`로 분리**한다. 치수 방향은 사용자 의도이므로 기하에서 역산하지 않는다.
  2. 화살표·문자 크기를 **모델 mm로 고정**한다(화살표 3.5 mm 등). 화면과 SVG가 같은 좌표를 그려 golden 비교가 성립한다.
  3. `Dimension`에 **공차 필드를 지금 연결**해 "100.00 ±0.20" 형태의 완전한 라벨을 만든다.
- **대안:**
  - `Linear` 유지 + `|dx| >= |dy|` 자동 판별: 스키마 변경이 없는 대신 45° 근방에서 의도와 어긋나고, 끝점을 드래그해 기울기가 45°를 넘는 순간 치수 방향이 예고 없이 뒤집힌다. 00 문서 3절 "원본 데이터와 표현 분리"에 반한다.
  - 화면 px 고정 또는 mm+px clamp: 화면 가독성은 좋아지지만 "화면에서 본 것 = 출력물"이 깨지고 규칙이 둘로 늘어난다.
  - 공차 연결을 뒤로 미루기: 변경 범위는 작아지지만 `Dimension` 스키마를 두 번 바꾸고 마이그레이션도 두 번 쓰게 된다.
- **귀결:**
  - **저장 스키마 v1 → v2.** v1의 `"kind":"linear"`는 v2에 대응 값이 없다. 마이그레이션에서 `|dx| >= |dy|` 판정으로 `horizontal`/`vertical`로 승격하고, 원본은 비파괴 복사본으로 보존한다(05 문서 2절 "silent overwrite 금지"). 레포 전환 문서가 요구하는 v1→v2 경로의 첫 실전 사례가 된다.
  - **순환 의존을 피하기 위해 공차 필드는 `ToleranceSpec`이 아니다.** `cad_tolerance`가 `cad_core`에 의존하므로 `cad_core::Dimension`이 `ToleranceSpec`을 담으면 순환이 생긴다. 또한 `ToleranceSpec`은 `nominal`을 품고 있어, 그것을 저장하면 기하에서 계산한 측정값과 조용히 어긋날 수 있다(11 문서 "단순 text span 금지", "기하 값과 표시용 반올림 분리"). 따라서 `cad_core`에는 nominal 없는 편차만 담는 `DimensionTolerance`를 두고, nominal은 항상 기하에서 계산한다.
  - **Phase 5의 `cad_render -> cad_geometry` 비의존 결정을 번복한다.** 결정 2가 "화면과 SVG가 같은 좌표"를 요구하므로 배치 계산이 한 곳에 있어야 한다. `cad_render`가 `cad_geometry`·`cad_tolerance`에 의존하고 `dimension_layout()`을 제공하며, `cad_app`과 `cad_io`는 그 결과만 그린다. 02 문서의 의존성 다이어그램을 함께 갱신한다.
- **검증:** 11 문서 "치수선 배치 규칙" 절의 테스트 오라클(기댓값이 명시된 좌표 케이스), v1 fixture의 열기→마이그레이션→저장→재열기, 화면과 SVG의 동일 좌표 비교, 공차 3종 라벨 포맷.
- **상태:** ACCEPTED (2026-11-09 사용자 승인) · **구현 검증 대기.** 결정은 확정이고 구현·테스트 증거는 아직 없다.
