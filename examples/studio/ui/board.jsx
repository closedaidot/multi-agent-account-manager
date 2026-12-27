/*! react and runtime dependencies
MIT License

Copyright (c) Meta Platforms, Inc. and affiliates.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
*/
import { useState, useEffect } from "react";
import { createRoot } from "react-dom/client";
import "./studio.css";
const api = window.diehao;
function Board() {
  const [text, setText] = useState("");
  const [notice, setNotice] = useState("");
  const [ready, setReady] = useState(false);
  useEffect(() => {
    api.request("load").then(saved => {
      setText(api.getState() ?? saved ?? "");
      setReady(true);
    }).catch(e => setNotice(e.message));
  }, []);
  async function save() {
    try {
      await api.request({text});
      setNotice("已保存，下一次备份会更新归档页。");
    } catch(e) { setNotice(e.message); }
  }
  return <main><small>工作日志 · React</small><h1>今天完成了什么？</h1>
    <textarea aria-label="日志内容" value={text} maxLength={5000} disabled={!ready}
      onChange={e=>{ setText(e.target.value); api.setState(e.target.value); setNotice(""); }}/>
    <footer><button onClick={save} disabled={!ready}>保存日志</button><span>{text.length} / 5000</span></footer>
    <p role="status">{notice}</p></main>;
}
createRoot(document.getElementById("root")).render(<Board/>);
