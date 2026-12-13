// Küçük harita: şehir ve çevresi (arazi, göl, seyir yolları) bir kez büyük
// bir tuvale çizilir; her karede motor merkezde, gidiş yönü yukarı olacak
// biçimde dairesel pencereden gösterilir. Yıkama ve seyir noktaları simge.

import { poiIcon, makePois, fmtDist, drawCityBase, TARGET } from "./map-draw.js";

const PX = 1.1; // piksel / metre (arka plan tuvali)
const VIEW = 170; // pencere yarıçapı (m)

export class Minimap {
  constructor(canvas, track, world, { pois, view = VIEW, px = PX } = {}) {
    this.c = canvas;
    this.view = view;
    this.px = px;
    this.pois = pois ?? makePois(world);
    this.target = null;
    this.ctx = canvas.getContext("2d");
    const [x0, z0, x1, z1] = world.data.map_bounds || world.bounds || [-200, -200, 200, 200];
    this.x0 = x0 - 200;
    this.z0 = z0 - 200;
    const W = Math.ceil((x1 - x0 + 400) * px), H = Math.ceil((z1 - z0 + 400) * px);
    this.bg = document.createElement("canvas");
    this.bg.width = W;
    this.bg.height = H;
    const g = this.bg.getContext("2d");
    g.fillStyle = "rgba(14,12,20,.85)";
    g.fillRect(0, 0, W, H);
    drawCityBase(g, world, track, (x, z) => [(x - this.x0) * px, (z - this.z0) * px], px);
  }

  draw(x, z, yaw) {
    const g = this.ctx, W = this.c.width, H = this.c.height;
    const R = Math.min(W, H) / 2;
    const s = R / this.view / this.px; // tuval pikseli -> ekran pikseli
    g.clearRect(0, 0, W, H);
    g.save();
    g.beginPath();
    g.arc(W / 2, H / 2, R - 1, 0, Math.PI * 2);
    g.clip();
    g.translate(W / 2, H / 2);
    g.rotate(yaw); // gidiş yönü yukarı
    g.scale(s, s);
    g.drawImage(this.bg, -(x - this.x0) * this.px, -(z - this.z0) * this.px);
    g.restore();
    // İlgi noktaları: simgeler dik kalsın diye dönüşüm elle
    const cs = Math.cos(yaw), sn = Math.sin(yaw), k = R / this.view;
    const toScr = (wx, wz) => {
      const dx = wx - x, dz = wz - z;
      return [W / 2 + (dx * cs - dz * sn) * k, H / 2 + (dx * sn + dz * cs) * k];
    };
    for (const P of this.pois) {
      const [sx, sy] = toScr(P.center[0], P.center[1]);
      if (Math.hypot(sx - W / 2, sy - H / 2) < R - 9) poiIcon(g, P, sx, sy, 8, P === this.target);
    }
    // Hedef: görünmüyorsa kenarda yön oku, altta mesafe
    if (this.target) {
      const [tx, ty] = toScr(this.target.center[0], this.target.center[1]);
      const d = Math.hypot(this.target.center[0] - x, this.target.center[1] - z);
      const a = Math.atan2(ty - H / 2, tx - W / 2);
      if (Math.hypot(tx - W / 2, ty - H / 2) >= R - 9) {
        g.save();
        g.translate(W / 2 + Math.cos(a) * (R - 11), H / 2 + Math.sin(a) * (R - 11));
        g.rotate(a);
        g.fillStyle = TARGET;
        g.strokeStyle = "rgba(10,8,16,.85)";
        g.lineWidth = 2;
        g.beginPath();
        g.moveTo(9, 0);
        g.lineTo(-6, 7);
        g.lineTo(-6, -7);
        g.closePath();
        g.fill();
        g.stroke();
        g.restore();
      }
      g.font = '600 17px "Barlow Condensed", system-ui, sans-serif';
      g.textAlign = "center";
      g.lineWidth = 3;
      g.strokeStyle = "rgba(10,8,16,.85)";
      g.fillStyle = TARGET;
      g.strokeText(fmtDist(d), W / 2, H - 14);
      g.fillText(fmtDist(d), W / 2, H - 14);
    }
    g.strokeStyle = "rgba(255,255,255,.25)";
    g.lineWidth = 1.5;
    g.beginPath();
    g.arc(W / 2, H / 2, R - 1, 0, Math.PI * 2);
    g.stroke();
    g.fillStyle = "#ff6a2a";
    g.beginPath();
    g.moveTo(W / 2, H / 2 - 7);
    g.lineTo(W / 2 + 5, H / 2 + 5);
    g.lineTo(W / 2 - 5, H / 2 + 5);
    g.closePath();
    g.fill();
  }
}
