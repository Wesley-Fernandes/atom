//teste de requisição
import http from "node:http";

let requestCount = 0;
const server = http.createServer((req, res) => {
  const url = new URL(req.url ?? "/", `http://${req.headers.host ?? "localhost"}`);

  if (req.method === "GET" && url.pathname === "/") {
    requestCount++;
    res.writeHead(200, { "Content-Type": "text/plain; charset=utf-8" });
    res.end("Hello World");
    return;
  }

  res.writeHead(404, { "Content-Type": "text/plain; charset=utf-8" });
  res.end("Not Found");
});

server.listen(3000, () => {
  console.log("Server is running on port 3000");
});