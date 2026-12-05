# D5 DXF 서브셋

> 문서상태: **실행 기록**
> 문서버전: v2.2-draft (2026-12-01)
> 상위 결정: `종합_기획_문서/18_참고구현_정렬_결정.md`, `개발_과정_단계별/00_개발_로드맵_마일스톤.md`

ASCII DXF R12에서 읽고 쓰는 기록은 `LINE`, `CIRCLE`, `ARC`, `LAYER`다. 단위는 밀리미터(`$INSUNITS` 4)다. 폴리라인, 사각형, 텍스트, 치수와 그 밖의 DXF 엔티티는 도면에 넣지 않고 손실 표에 센다. DWG와 바이너리 DXF는 읽지 않는다. `.cadproj`는 원본이며, DXF를 쓰는 함수는 그 파일을 바꾸지 않는다.

```text
cad_cli export-dxf in.cadproj out.dxf
cad_cli import-dxf in.dxf out.cadproj
```

손실 표는 stdout에 남는다.

## 테스트

`cargo test -p cad_io -p cad_cli` 통과. 이 단계의 테스트는 다음이다.

- `dxf::tests::line_circle_arc_and_layer_round_trip`
- `dxf::tests::unknown_entity_is_counted_and_a_line_is_kept`
- `dxf::tests::binary_dxf_is_rejected`
- `dxf::tests::save_dxf_leaves_the_native_file_unchanged`
- `cad_cli::tests::export_dxf_keeps_the_native_file_and_import_reads_the_line`
