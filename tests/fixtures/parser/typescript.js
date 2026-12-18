export let Color = /* @__PURE__ */ function(Color) {
	Color[Color["Red"] = 0] = "Red";
	Color["Green"] = "green";
	return Color;
}({});
export let Geometry;
(function(_Geometry) {
	const scale = _Geometry.scale = 2;
	function double(value) {
		return value * scale;
	}
	_Geometry.double = double;
})(Geometry || (Geometry = {}));
export function distance(a, b) {
	const dx = a.x - b.x;
	const dy = a.y - b.y;
	return Math.sqrt(dx * dx + dy * dy);
}
export class Counter {
	value;
	constructor(start = 0) {
		this.value = start;
	}
	increment(step = 1) {
		this.value += step;
		return this.value;
	}
}
