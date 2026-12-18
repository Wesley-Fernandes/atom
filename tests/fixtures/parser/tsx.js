export function Hello({ name, count = 1 }) {
	return /* @__PURE__ */ React.createElement("section", {
		className: "hello",
		"data-count": count
	}, /* @__PURE__ */ React.createElement("h1", null, "Hello, ", name, "!"), /* @__PURE__ */ React.createElement(React.Fragment, null, /* @__PURE__ */ React.createElement("span", null, "count: ", count)));
}
function countLabel(value) {
	return `#${value}`;
}
export const badge = /* @__PURE__ */ React.createElement("strong", null, countLabel(1));
