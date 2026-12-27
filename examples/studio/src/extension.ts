import { commands, database, files, notes, tasks, window } from "diehao";

const latest = () => database.get<string>("journal", "latest");

export function activate() {
  window.registerWebApp("sample.studio.board", async data => {
    if (data === "load") return latest();
    if (typeof data !== "object" || data === null || !("text" in data) ||
      typeof data.text !== "string" || data.text.length > 5000) throw Error("日志格式错误");
    await database.put("journal", "latest", data.text);
    return true;
  });
  window.registerWebApp("sample.studio.archive", async () => {
    if (!(await files.list()).includes("snapshot.txt")) return "还没有快照，请先保存日志并执行一次备份。";
    return files.readText("snapshot.txt");
  });
  tasks.registerTask("backup", async () => {
    const text = await latest();
    if (!text) return "没有需要备份的日志";
    await files.writeText("snapshot.txt", text);
    window.refreshView("sample.studio.archive");
    return "已保存快照";
  });
  commands.registerCommand("sample.studio.publish", async () => {
    const text = await latest();
    if (!text) return "请先保存日志";
    const id = await notes.save({title: "工作日志", text, tags:["日志"]});
    return "已保存笔记 " + id;
  });
}
