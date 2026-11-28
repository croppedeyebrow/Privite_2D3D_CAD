# 2D CAD 엔티티, 스케치, Solver

> 문서상태: **v2.2 정렬 적용**  
> 문서버전: v2.2-draft (2026-11-28)  
> 문서목적: 2D 제도 엔티티와 파트 스케치
> 상위 결정: `18_참고구현_정렬_결정.md`

제도 엔티티의 다음 구현은 D3 치수와 D4 폴리라인·직교·모서리 히트다. 스케치 구속은 S1이며, 솔버는 소형 Rust 구현이다(ADR-004). AutoCAD 명령 동등은 목표가 아니다.

---

## 1. 두 종류의 2D 엔티티를 분리

| 항목 | Drawing Entity | Sketch Entity |
|---|---|---|
| 목적 | 건축·기계 도면 표시·출력 | 3D feature의 기준 프로파일 |
| 좌표 | Sheet/Model XY, 단위·축척 명시 | 고유 Sketch Plane 내 UV, 3D Transform 포함 |
| 구속조건 | 치수 주석 중심 | 기하·치수 **해결해야 할 구속** |
| 리컴퓨트 | 렌더/레이아웃 | Solver → profile → Feature DAG downstream |
| 출력 | SVG/PDF/DXF | 필요 시 SVG/DXF + 3D solid 생성 입력 |

서로 엔티티 ID/geometry를 공유할 수는 있지만, 도메인 의미와 변경 규칙을 결합시키지 않습니다. Drafting의 시각 치수가 반드시 Sketch의 구속조건을 뜻하지는 않습니다.

## 2. geometry 기본 타입

- `Point2(x,y)`, `Vector2`, `LineSegment2`, `InfiniteLine2`, `Circle2`, `Arc2`, `Polyline2`, `Spline2(P1)`, `Transform2`.
- `Point3(x,y,z)`, `Vector3`, `Plane3(origin, normal, x_axis, y_axis)`, `Transform3`.
- 저장 단위 mm, f64 좌표. 화면/GL shader f32는 별도 변환 및 camera-relative 좌표 사용.
- 내부 angle 단위 radians, UI deg 병기. 법선/축 정규화 및 오른손 좌표계 테스트.
- 유효값: 모든 실수 finite, radius>0, zero-length line 거부/경고, 행렬 invertibility 검사.

## 3. 수치 오차와 robust predicates

- 전역 상수 `epsilon = 1e-6` 하나로 모든 연산 처리 금지. `ToleranceContext`에 절대·상대·각도/스냅·모델 범위·커널 해상도 따로 보관.
- float equality가 아닌 거리/방향/교점 결과의 `None`, `Unique`, `Overlapping`, `NearDegenerate` 같은 명시적 결과형.
- 고정밀 기하 계산과 UI snap 반경(화면 pixel), kernel B-Rep tolerance는 서로 다른 도메인.
- 속성 테스트: parallel/collinear intersection, tiny segments, 1km 규모 모델 좌표, almost tangent arcs, reversed polyline winding.

## 4. Snapping / Hit testing

- Candidate phase: viewport bbox를 world/plane으로 역변환, 공간 인덱스에서 근접 도형 찾기.
- Candidate types: endpoint, midpoint, center, perpendicular foot, tangency(P1), intersection, grid point.
- Ranking: 명시 snap override > visual proximity × 타입 가중치; 같은 조건에서 안정 ID 정렬로 일관성 확보.
- Selection broad-phase AABB/SpatialIndex + narrow-phase analytic distance; 화면 픽셀 tolerance를 위치/zoom에 따라 world tolerance로 변환.
- Hover과 commit 시점의 snap 정보를 분리 기록, confirm 시 재검증.

## 5. Sketch Constraint Graph

**대상:** point/segment/arc/circle + Constraint. 초기 관계는 coincident, fixed, horizontal, vertical, parallel, perpendicular, equal length/radius, distance, angle, radius, concentric(연동 지원 범위 검증 후만 노출).

**상태:**
- `UnderConstrained {estimated_dof}`
- `FullyConstrained`
- `OverConstrained {conflicting_constraint_ids}`
- `Redundant {constraint_ids}`
- `SolveFailed {diagnostic}`

주의: solver마다 정확한 DOF/충돌 집합 제공 능력이 다르므로 라이브러리 API가 미지원일 때 **추정과 확정 진단을 구분 표시**합니다.

### 초기 Solver 채택 게이트

1. 실제 라이브러리 통합 난이도(Windows 빌드 및 배포).
2. 기초 constraint 8~10개 조합, 구속 중복/충돌/수렴 실패 탐지.
3. 속도(30/100/500 기하 객체 포함 stress case).
4. 라이선스와 정적/동적 링크 정책.
5. 공차 및 반복 실행 결과 안정성.

**SolveSpace/libslvs**는 검토 대상이나 공식 사이트에 GPLv3 및 링크 제약 안내가 있으므로, 상용/비공개 프로그램을 배포할 계획이라면 라이선스 검증 전 채택하지 않습니다. 라이선스 불일치 시 다른 라이브러리 또는 제한된 자체 solver로 범위를 조정합니다.

## 6. 닫힌 프로파일 검증

- endpoint linkage, `wire.is_closed`, self-intersection, duplicate segment, orientation, hole containment/overlap.
- outer loop + nested inner loops를 분리하여 **구멍이 있는 면 영역** 생성.
- 끊긴 윤곽은 gap endpoint와 mm 거리 표시.
- Recompute 전에 feature semantics(단일 solid or multi-solid allowed)를 판정.
- valid 2D sketch라도 뒤 단계 extrude/cut 실패 가능하므로 kernel shape validity를 추가 적용.

## 7. Dimension / Tolerance

- `Dimension`의 참조는 원본 geometry 및 expression. 단순 text span 금지.
- 공차 모델: symmetric ±, asymmetric +/-, limit max/min; 계산 trace 및 원본 입력 목록 보존.
- 기하 값과 표시용 반올림 분리, 단위변환/소수점 유효자릿수 정책.
- **도면 표기용 공차와 파라메트릭 sketch driving dimension은 의미가 다름.** 검증 UI에 표시.
- GD&T, ISO fits, datum 및 법적/제조 표준 적합 판정은 P2 별도 전문기능 검증 범위.

## 8. 수용 테스트 데이터

- S-01: 100×60 rectangle Fully constrained after anchors; 100→120 change expected area.
- S-02: 외곽 사각형+내부 원 10mm, extrude 시 hole 정상.
- S-03: 0.01mm gap polygon → 폐합 실패 및 gap 위치 표시.
- S-04: 서로 충돌하는 90mm/100mm 제약 → conflicting constraints report.
- S-05: unit input `1 cm`→stored `10.0 mm` 일관성.
- S-06: Sketch XY→유효한 world plane transform 후 extrude direction 유지.
