# leyes-mcp

[English](README.md) · **Español**

Servidor MCP con el texto de las leyes peruanas. Tu asistente pregunta con palabras de todos los días o con una cita, y
recibe el artículo literal, su vigencia con la fuente que la sustenta y el enlace al documento de origen. Si no tiene la
norma, lo dice en lugar de completarla.

Es un binario en Rust y un archivo de datos: responde en tu computadora, sin conexión a internet. Las preguntas y las
respuestas van en español.

> No es asesoría legal ni una edición oficial. Antes de tomar una decisión, abre el enlace de la respuesta y revisa el
> documento de origen.

## Un ejemplo

Alguien pregunta: «Me mordió el perro de la vecina, ¿quién paga el doctor?». El asistente llama a `search_law` y agrega
en `also` cómo lo diría la ley:

```json
{
  "query": "me mordió el perro de la vecina, quién paga el doctor",
  "also": ["responsabilidad por daño causado por animal"],
  "limit": 1
}
```

Respuesta:

```text
1. Decreto Legislativo 295, art. 1979
LIBRO VII: FUENTES DE LAS OBLIGACIONES > SECCIÓN SEXTA: Responsabilidad Extracontractual
CÓDIGO CIVIL | vigente (según Norma actualizada de El Peruano, edición del 2025-01-23.) | publicada: fecha desconocida | texto consolidado | https://diariooficial.elperuano.pe/Normas/obtenerDocumento?idNorma=60
Responsabilidad por daño causado por
animal
Artículo 1979.- El dueño de un animal o aquel
que lo tiene a su cuidado debe reparar el daño que
éste cause, aunque se haya perdido o extraviado, a
no ser que pruebe que el evento tuvo lugar por obra
o causa de un tercero.

Corte de los datos: 2026-12-31
```

La misma respuesta llega también como JSON en `structuredContent`.

## Instalación

Se compila desde el código: no hay binarios publicados ni un servidor público. El repositorio tampoco trae los textos de
las normas, así que armas tu propio archivo de datos.

Necesitas `git`, [rustup](https://rustup.rs) (instala la versión de Rust que fija `rust-toolchain.toml`) y un compilador
de C.

### 1. Compila

```bash
git clone https://github.com/Kembec/leyes-mcp
cd leyes-mcp
cargo build --release --bins
```

### 2. Reúne los textos

La fuente mínima son las normas actualizadas de El Peruano. En macOS, con `jq` y las herramientas de línea de comandos de
Xcode:

```bash
scripts/elperuano-updated.sh data
```

Hace una solicitud por segundo y, si se corta, continúa donde quedó. En otro sistema, deja los archivos así:

| Ruta en `data/raw/elperuano-updated/` | Contenido |
|---|---|
| `catalogue.json` | la respuesta de `https://diariooficial.elperuano.pe/Normas/consultarNormasActualizadas` |
| `txt/<IdNorma>.txt` | el texto en UTF-8 del PDF de `https://diariooficial.elperuano.pe/Normas/obtenerDocumento?idNorma=<IdNorma>`, con un salto de página (`\f`) entre páginas |
| `retrieved_at` | la fecha de descarga, `aaaa-mm-dd` |

### 3. Arma el archivo de datos

```bash
target/release/leyes-build --data data --out leyes.data --only elperuano
```

Al terminar imprime cuántas normas y artículos entraron, y qué dejó fuera y por qué.

### 4. Regístralo en tu cliente MCP

El servidor habla por stdio. En los clientes que usan `mcpServers`, con rutas absolutas:

```json
{
  "mcpServers": {
    "leyes": {
      "command": "/ruta/a/leyes-mcp/target/release/leyes-mcp",
      "args": ["--data", "/ruta/a/leyes-mcp/leyes.data"]
    }
  }
}
```

En Claude Code:

```bash
claude mcp add leyes -- /ruta/a/leyes-mcp/target/release/leyes-mcp --data /ruta/a/leyes-mcp/leyes.data
```

Sin `--data`, el servidor usa la variable `LEYES_DATA` y, si no existe, el archivo `leyes.data` que esté junto al
binario.

## Herramientas

| Herramienta | Qué responde | Parámetros |
|---|---|---|
| `search_law` | artículos ordenados para una pregunta o unas palabras, con un fragmento literal | `query`; opcionales: `also`, `limit` (6, hasta 20), `norm`, `rank`, `from`, `to`, `status`, `jurisdiction` |
| `read_law` | el texto literal de una cita («art. 1351 del Código Civil», «Ley 29733, art. 14») o de una norma entera, por partes | `citation`; opcionales: `offset`, `limit` (6000 bytes, hasta 40,000) |
| `trace_law` | qué normas modifican, derogan, incorporan, reglamentan o citan a otra, y a cuáles afecta ella, con el texto que lo dice | `citation`; opcional: `relation` |
| `law_coverage` | qué normas hay y cuáles faltan, por rango y periodo | opcionales: `rank`, `from`, `to`, `jurisdiction` |

Todas son de solo lectura y sus respuestas terminan con la fecha de corte de los datos.

**Usa `also` cuando la pregunta venga de una persona.** Recibe hasta cuatro formas de decir lo mismo con los términos de
la ley. En el ejemplo de arriba, sin `also`, el primer resultado es un artículo sobre pozos entre vecinos.

### Cómo leer la vigencia

| Dice | Significa |
|---|---|
| `vigente (según …)` | la fuente citada la da por vigente a la fecha de esa edición, no a la de hoy |
| `derogada` | la fuente o la norma que la deroga lo dice |
| `vigencia no confirmada` | ninguna fuente cargada lo sustenta |

Los avisos (`Aviso:`) te dicen cuándo revisar un texto con más cuidado: puede estar como se publicó, sin modificaciones
posteriores, venir de una imagen o ser una copia no oficial. `no la tengo` no significa que la norma no exista.

## De dónde salen los textos

| Fuente | Qué aporta |
|---|---|
| [Normas actualizadas de El Peruano](https://diariooficial.elperuano.pe/Normas) | textos con sus modificaciones incorporadas; tienen prioridad sobre las demás fuentes |
| [crafter-research/legalize-pe](https://github.com/crafter-research/legalize-pe) | colección abierta de normas nacionales y regionales; entra sin vigencia confirmada |
| [Buscador de El Peruano](https://busquedas.elperuano.pe) | normas por fecha de publicación, como se publicaron |
| [Archivo digital del Congreso](https://www.leyes.congreso.gob.pe) | leyes escaneadas, entre ellas las más antiguas; si un texto se leyó de la imagen, la respuesta avisa que puede tener erratas |

**El SPIJ no se consulta.** Una norma que solo esté ahí no entrará en tus datos. Parte de los textos de `legalize-pe`
declara al SPIJ como origen, con corte a junio de 2026, y la respuesta lo avisa.

### Agregar las otras fuentes

Se suman a las normas actualizadas. Sin `--only elperuano`, `leyes-build` exige `legalize-pe`; las otras dos son opcionales.

```bash
# legalize-pe, en la versión que revisa docs/contract.md
git clone https://github.com/crafter-research/legalize-pe data/raw/legalize-pe
git -C data/raw/legalize-pe checkout 45109e4b9e01

# Buscador de El Peruano: índice y textos
cargo build --release --locked --manifest-path crates/ingest/Cargo.toml
crates/ingest/target/release/leyes-ingest --data data backfill

# Archivo del Congreso: solo en macOS, con jq, zstd y las herramientas de línea de comandos de Xcode
mkdir -p data/coverage/_congreso
scripts/congress-scan.sh data
scripts/congress-ledger.sh data
scripts/congress-archive.sh data

# Archivo de datos con todo lo reunido
target/release/leyes-build --data data --out leyes.data
```

Las descargas de El Peruano y del Congreso hacen una solicitud por segundo y tardan horas. Si se cortan, repite el mismo
comando y continúan. Los demás comandos de `leyes-ingest`, incluida la actualización diaria, están en
[crates/ingest/README.md](crates/ingest/README.md).

Para usar las normas a medida que llegan, `scripts/refresh.sh data 6` arma `data/leyes.data` cada 6 horas hasta que pase
un periodo sin textos nuevos. Solo reemplaza el archivo en uso si al menos 78 de las 90 preguntas de desarrollo siguen
encontrando su artículo y no se pierde más del 1 % de los artículos desde la
corrida anterior.

## Servidor HTTP

```bash
target/release/leyes-mcp --data leyes.data --http 127.0.0.1:8080
```

Atiende MCP por Streamable HTTP en `POST /mcp`, sin sesiones ni flujos de eventos, y su estado en `GET /healthz`.

**No lo expongas directo a internet.** No tiene TLS ni corta a un cliente que envía el cuerpo muy lento: necesita delante
un proxy que ponga TLS y reciba la solicitud completa antes de pasarla. [edge/](edge/README.md) es uno para Cloudflare
Workers.

| Límite | Valor | Se cambia con |
|---|---|---|
| Solicitudes por cliente (IPv4 o bloque IPv6 /64) | 60 por minuto, hasta 20 seguidas; después, `429` | `--per-minute`, `--burst` |
| Hilos y cola de espera | 4 y 64; con la cola llena, `503` | `--threads`, `--queue` |
| Cuerpo de la solicitud | 32 KiB, un mensaje por solicitud | fijo |
| Texto por llamada a `read_law` | 12,000 bytes | fijo |
| Citas distintas que se leen por llamada | 8; la respuesta avisa si quedó alguna fuera | fijo |

- `LEYES_ALLOWED_ORIGINS`: orígenes de navegador permitidos, separados por comas. Sin ella, toda solicitud con cabecera
  `Origin` recibe `403`.
- `LEYES_EDGE_KEY`: si la defines, el proxy debe enviar ese secreto en `X-Edge-Key`; sin él, `403`.
- `--trust-proxy`: identifica al cliente por `CF-Connecting-IP`. Actívalo solo si tu proxy sobrescribe esa cabecera;
  si no, cualquiera puede inventarla y evadir el límite.

## Límites que conviene conocer

- Con solo las normas actualizadas de El Peruano, las normas no traen fecha de publicación: `from` y `to` no devuelven
  resultados.
- La búsqueda compara palabras, no significados. Una pregunta coloquial puede fallar si no se usa `also`; el motivo está
  en la [decisión 0001](docs/decisions/0001-lexical-search-without-embeddings.md).
- `law_coverage` calcula un porcentaje solo para los rangos que tienen un catálogo oficial cargado.

## Cifras

Medidas el 31 de diciembre de 2026 en una máquina de GitHub con Apple Silicon, con [measure.yml](.github/workflows/measure.yml):

| Textos cargados | Normas con texto | Artículos | Archivo de datos | Búsqueda típica | Con `also` | Memoria |
|---|---|---|---|---|---|---|
| Normas actualizadas de El Peruano | 237 | 21,030 | 10.5 MB | 2.2 ms | 5.8 ms | 20 MB |
| Esas y `legalize-pe` | 21,058 | 175,843 | 148 MB | 4.8 ms | 11 ms | de 105 a 125 MB |

La mayor parte de esa memoria es el archivo de datos proyectado por el sistema, que la recupera cuando la necesita. El
binario pesa 1.3 MB.

### Preguntas que nunca había visto

Las 60 preguntas de [eval/test.jsonl](eval/test.jsonl) se escribieron aparte y se mantuvieron ocultas para quien construía
el buscador. Las respondió una sola vez, el 31 de diciembre de 2026, con todas las fuentes cargadas. Aciertos:

| Tipo de pregunta | Total | Sin `also` | Con `also` |
|---|---|---|---|
| Coloquial | 24 | 5 | 23 |
| Profesional | 12 | 10 | 10 |
| Cita de un artículo | 14 | 10 | 10 |
| Qué norma rige ahora | 6 | 6 | 6 |
| Cita de un artículo o una norma que no existe | 4 | 4 | 4 |
| **Todas** | **60** | **35** | **53** |

En las cuatro citas falladas, `read_law` no respondió con otro artículo: en una dijo que no tenía el texto y en tres pidió
aclarar la norma. Las formas cortas como «C.T.» se agregaron después, así que estas preguntas ya no miden nada nuevo. Las
formulaciones de `also` las escribió un modelo de lenguaje que solo vio las preguntas:
[eval/test-also.jsonl](eval/test-also.jsonl).

### Preguntas usadas para desarrollarlo

Aciertos con las 90 preguntas de [eval/dev.jsonl](eval/dev.jsonl) y las normas actualizadas de El Peruano:

| Tipo de pregunta | Total | Sin `also` | Con `also` |
|---|---|---|---|
| Coloquial | 36 | 23 | 32 |
| Profesional | 18 | 15 | 15 |
| Cita de un artículo | 21 | 18 | 18 |
| Qué norma rige ahora | 9 | 9 | 9 |
| Cita de un artículo o una norma que no existe | 6 | 6 | 6 |
| **Todas** | **90** | **71** | **80** |

Acertar es traer el artículo esperado entre los cinco primeros resultados; en una cita, leer el artículo correcto, y en
una que no existe, decirlo. **Estas preguntas se usaron para desarrollar el buscador: el resultado no predice cómo
responderá a preguntas nuevas.**

Para repetir la medición sin `also`:

```bash
target/release/leyes-eval target/release/leyes-mcp leyes.data eval/dev.jsonl --misses
```

## Desarrollo

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

El formato de los registros, las fuentes admitidas y los criterios de aceptación están en
[docs/contract.md](docs/contract.md).

## Licencia y derechos

- **Código**: [MIT](LICENSE), © 2026 Kembec.
- **Textos oficiales**: no tienen derecho de autor. El Decreto Legislativo 822, art. 9, literal b, excluye los textos
  oficiales de carácter legislativo, administrativo o judicial, «sin perjuicio de la obligación de respetar los textos y
  citar la fuente». Si los reutilizas, no los alteres y cita la fuente que trae cada respuesta.
- **legalize-pe**: parte de los textos viene de esta colección, que tiene su propia
  [licencia MIT](https://github.com/crafter-research/legalize-pe/blob/main/LICENSE). Si distribuyes un archivo de datos
  armado con ella, incluye ese aviso.
