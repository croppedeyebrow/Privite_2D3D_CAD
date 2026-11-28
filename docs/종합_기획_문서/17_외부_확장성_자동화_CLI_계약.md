# CLI·배치·향후 플러그인 설계

> 문서상태: **v2.2 정렬 적용**  
> 문서버전: v2.2-draft (2026-11-28)  
> 문서목적: CLI·배치·이후 자동화
> 상위 결정: `18_참고구현_정렬_결정.md`

CLI는 별도 도메인을 갖지 않는다. D2 이후에는 GUI와 같은 명령 이름을 재생한다. MCP와 플러그인은 그 레지스트리가 생긴 뒤의 얇은 호출자다. 지금 범위에 넣지 않는다.

---

## 7. 실행/검증 명령(예시 계약)

```text
cad validate model.cadstudio --strict
cad inspect model.cadstudio --entities --features
cad export model.cadstudio --format step --out part.step
cad export model.cadstudio --format stl --deflection-mm 0.1 --out part.stl
cad render model.cadstudio --preset studio --size 1920x1080 --out hero.png
cad recover model.cadstudio.autosave --out recovered.cadstudio
```

`render`·`--format step` 등의 실제 지원은 각 단계 구현 뒤에 활성화합니다. CLI는 코어의 별도 구현이 아니라 동일 application service 호출자로 유지합니다.

## CLI 안정 인터페이스

| 명령 | 단계 | 오류 처리 |
|---|---|---|
| `validate` `inspect` `export`(SVG) `recover` `batch-export` | 이미 CLI에 있음 | 비정상 파일은 리포트 후 비제로 종료. recover는 원본을 덮어쓰지 않음 |
| `run` (명령 이름 재생) | D2 | GUI와 같은 레지스트리. 실패한 명령은 문서를 그대로 둠 |
| `export` DXF 서브셋 | D5 | 손실 표를 stdout에 남김 |
| `export` STEP | S4, 어댑터 승인 후 | 미구현이면 명시적 실패 |
| MCP / 제어 채널 | S5 이후 | 레지스트리 밖의 상태를 바꾸지 않음 |

- CLI 입력은 UI와 동일한 application service로 처리합니다.
- 향후 스크립트/플러그인은 버전 고정 API, sandbox, resource budget, deterministic batch 계약이 마련된 후 검토합니다.
