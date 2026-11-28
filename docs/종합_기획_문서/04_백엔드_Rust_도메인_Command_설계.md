# in-process BE 도메인과 명령·동시성

> 문서상태: **v2.2 정렬 적용**  
> 문서버전: v2.2-draft (2026-11-28)  
> 문서목적: in-process 도메인과 명령
> 상위 결정: `18_참고구현_정렬_결정.md`

제도 `Drawing`과 파트 `Document`는 별도 타입이다. 둘 다 L4 명령으로만 바뀐다. 아래 스키마의 파트 필드는 S 단계에서 생긴다. 지금 코드의 원본은 `cad_core::Project`/`Drawing`이다.

---

## 4. 주요 도메인 스키마(개념 정의)

```rust
// Rust 유사 의사코드입니다. 확정 API 및 컴파일되는 코드가 아닙니다.
struct Document {
    id: DocumentId,
    schema_version: u32,
    units: Units,
    params: ParameterTable,
    sketches: Map<SketchId, Sketch>,
    draftings: Map<DrawingId, Drawing>,
    bodies: Map<BodyId, BodyDefinition>,
    features: FeatureDag,
    materials: Map<MaterialId, Material>,
    sheets: Map<SheetId, Sheet>,
    revision: u64,
}
struct Sketch { id: SketchId, plane: PlaneRef, geometry: Vec<SketchEntity>,
                constraints: Vec<Constraint>, solver_status: SolverStatus }
struct Feature { id: FeatureId, kind: FeatureKind, inputs: Vec<FeatureRef>,
                 params: ParameterRefs, status: FeatureStatus }
struct ShapeRevision { id: ShapeRevisionId, source: FeatureId,
                       brep_cache_key: CacheKey, valid: bool }
```

- **DocumentId/FeatureId/EntityId**는 JSON/native 파일에서 유지되는 논리 ID.
- **ShapeHandle/BRep**는 커널 런타임의 불투명 객체·영속 캐시 또는 바이너리 형태.
- **TopologySelection**은 `FeatureId + SubshapeSelector + geometric signatures + ambiguity status`로 표현하며, FaceIndex를 영구 저장하지 않습니다.
- **Undo/Redo**는 명령만 복제하면 안 될 수 있어 canonical input command + before/after snapshot 또는 inverse 값을 조합하고 재생성 결과를 검증합니다.

## 5. 명령과 재생성 처리

```text
UI  -> Draft Input (temporary)
    -> Typed Command {expected_revision, affected_ids, parameters}
    -> Permission / Locked-Layer / units / validity precheck
    -> Apply on staging document
    -> Calculate dirty feature subtree (no commit yet)
    -> Kernel recompute on model worker
    -> Shape validity + referential integrity
    -> atomic commit Document revision N+1 OR rollback
    -> undo journal + autosave enqueue
    -> Render scene snapshot/revision published
    -> GPU upload scheduled (cache derived)
```

- 계산이 오래 걸릴 때 UI는 마지막 성공 스냅샷을 계속 표시한다.
- `expected_revision`이 맞지 않으면 그 결과는 버린다.
- 솔리드 재계산은 단일 작업에서 직렬로 수행하고 Result로 돌려준다.
- 피처 단위로 커널을 호출한다.

## 6. 언어·런타임 정책

- Rust가 문서, 명령, 스케치, 저장, CLI, 커널 포트를 담당한다.
- C++ 커널은 현행 계획에 없다.
- wgpu는 3D 뷰 단계(S3)의 검토 항목이다.
- 웹과 MCP는 S5 뒤다. 그 전에는 CLI가 명령 레지스트리를 호출한다.
- `#![forbid(unsafe_code)]`는 워크스페이스 전체에서 유지한다.

## 핵심 계약(설계용 인터페이스)

```rust
// 개념적 의사코드: 구체적인 crate 타입/컴파일 성공을 약속하지 않습니다.
pub trait DocumentCommandHandler {
    fn execute(&mut self, expected_revision: u64, command: DrawingCommand)
        -> Result<CommittedRevision, CadError>;
}

pub trait SolidKernelPort {
    fn extrude(&self, profile: ProfileRef, depth_mm: f64)
        -> Result<ShapeRevision, KernelError>;
    fn cut(&self, base: ShapeRef, tool: ShapeRef)
        -> Result<ShapeRevision, KernelError>;
    fn validate(&self, shape: ShapeRef) -> Result<ShapeValidity, KernelError>;
}
```

- `expected_revision`으로 비동기 stale result와 동시 수정 충돌을 식별합니다.
- Geometry/Kernel 결과는 staging 모델에서 검증 후 commit합니다.
- UI는 Document를 직접 mutate하지 않으며 읽기용 snapshot으로 렌더링합니다.
- 외부 STEP ID, DXF handle, 커널 face index는 내부 StableID의 대체값이 아닙니다.


## Feature 재계산 규약

```text
사용자 치수 편집 → Typed Command → staging Document
→ DAG affected descendants 계산 → solver 검사
→ dedicated kernel worker에서 재계산 → B-Rep validity
→ topology reference reconciliation → commit OR rollback
→ cache invalidation → tessellation → GPU snapshot publish
```

**실패 규칙:** 순환 참조·해결 불가능한 구속·커널 연산 실패·면 참조 모호성·피처 유효성 실패는 기존 Document revision을 유지하고 오류 객체와 원인을 반환합니다. 커널의 스레드 안전성이 입증되기 전에는 모델 워커를 직렬화합니다.
