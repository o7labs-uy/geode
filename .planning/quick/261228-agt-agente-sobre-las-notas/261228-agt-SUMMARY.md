---
phase: quick-261228-agt
plan: 01
subsystem: main / agente + renderer
tags: [ia, agente, busqueda, non-destructive]
provides:
  - "runAgent: bucle modelo → herramientas sobre McpServer en proceso"
  - "AiTextProvider.converse (OpenRouter y CLIs)"
  - "IPC geode:ai-agent-ask / -cancel / -step; panel del agente (Ctrl+Shift+A)"
key-files:
  created:
    - "src/main/services/agent.ts"
    - "src/renderer/src/AgentPanel.tsx"
    - "src/shared/i18n/en/agent.ts"
    - "tests/agent.test.ts"
---

# Quick 261228-agt: Agente sobre las notas

Decisiones:
- Reusa las herramientas del MCP: mismas garantías (versionado, sin pisar, sin borrar).
- Búsqueda sin embeddings: el modelo traduce el pedido a palabras clave y sinónimos.
- Protocolo de herramientas en texto: un solo camino para OpenRouter y los CLIs.
- Topes: 15 vueltas por pedido, 40.000 caracteres por resultado.
- Claude Code corre sin herramientas, MCPs ni hooks propios.

Verificación: typecheck, tests y prueba en la app real con Claude Haiku (buscar,
editar, citar, cancelar e ignorar instrucciones escritas dentro de una nota).
Sin probar en vivo: OpenRouter, Codex y Gemini.
