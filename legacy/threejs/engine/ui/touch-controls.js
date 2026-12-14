// Dokunmatik sürüş kontrolleri: kaydırma bölgesi, iki dönüş düğmesi, fren
// ve gaz. Input sınıfının varsayılan kimlikleriyle (INPUT_IDS) eşleşir;
// stilleri ui/p3ge.css'tedir. Yazılar `labels` ile değiştirilebilir.

const DEFAULT_LABELS = {
  hint: "Dönmek için sağa sola kaydır",
  left: "Sola dön",
  right: "Sağa dön",
  brake: "Fren",
  gas: "Gaz",
  lift: "Yukarı kaydır, ön kalksın",
};

/**
 * Kontrolleri root'a ekler ve kapsayıcıyı döndürür (gizlemek için `hidden`).
 * Input'u bundan SONRA oluşturun ki öğeleri bulsun.
 */
export function mountTouchControls(root = document.getElementById("app"), { labels = {}, steer = "drag" } = {}) {
  const L = { ...DEFAULT_LABELS, ...labels };
  const el = document.createElement("div");
  el.className = "p3-touch";
  el.innerHTML = `
    <div id="steer-zone"><div id="steer-knob"></div><div class="hint"></div></div>
    <div class="p3-steer-buttons">
      <button id="steer-left"><svg viewBox="0 0 24 24"><path d="M15 5l-7 7 7 7" /></svg></button>
      <button id="steer-right"><svg viewBox="0 0 24 24"><path d="M9 5l7 7-7 7" /></svg></button>
    </div>
    <div class="p3-pedals">
      <button id="brake"></button>
      <button id="gas"><span class="lift-meter" aria-hidden="true"></span><span class="lbl"></span><small></small></button>
    </div>`;
  // Metinler textContent ile: oyunun verdiği etiketler HTML olarak yorumlanmasın
  el.querySelector(".hint").textContent = L.hint;
  el.querySelector("#steer-left").setAttribute("aria-label", L.left);
  el.querySelector("#steer-right").setAttribute("aria-label", L.right);
  el.querySelector("#brake").textContent = L.brake;
  el.querySelector("#gas .lbl").textContent = L.gas;
  el.querySelector("#gas small").textContent = L.lift;
  root.append(el);
  if (!document.body.dataset.steer) document.body.dataset.steer = steer;
  return el;
}
