// La llama Rust (dictation.rs) con cada cambio de etapa.
function set(state, text, sub) {
  document.getElementById("pill").className = state;
  document.getElementById("text").textContent = text;
  document.getElementById("sub").textContent = sub;
}
