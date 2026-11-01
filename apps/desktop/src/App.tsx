import "./App.css";

// M0 (T0.8): the window only renders. It has no Tauri commands and no permissions yet; the
// connection to Core arrives with the named pipe in M1 and the UI in M3.
function App() {
  return (
    <main className="status">
      <h1>Delego</h1>
      <p>Engine not connected</p>
    </main>
  );
}

export default App;
