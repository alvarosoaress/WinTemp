# Relatório 03: Clima, localização e geocodificação para app Rust no Windows 10/11

**Data de referência e acesso:** 27/12/2026. **Escopo:** pesquisa e arquitetura; nenhum código de produção foi criado.
**Legenda:** `[FATO]` = documentação primária ou teste ao vivo; `[REC]` = inferência ou recomendação.

## 1. APIs meteorológicas gratuitas

`[FATO]` Em 27/12/2026, Open-Meteo, MET Norway e Visual Crossing responderam 200 sem chave; wttr.in respondeu JSON; Bright Sky e NWS deram 404 fora de suas regiões.

| Provedor | Chave grátis | Limite grátis | Cobertura; atual | Código/ícone | Licença e uso | HTTPS/SLA |
|---|---|---|---|---|---|---|
| Open-Meteo | Não | 10 mil/dia; 5 mil/h; 600/min; 300 mil/mês | Global; `current` de modelo 15 min | WMO + `is_day` | CC BY 4.0; grátis só não comercial; atribuição com link | Sim; sem SLA grátis |
| MET Norway | Não; UA único com contato | 20 req/s; cache 30 min (Nórdicos) / 3 h | Global; 1ª série | `symbol_code` dia/noite | CC BY 4.0 + NLOD; comercial; atribuição | Sim; sem SLA |
| wttr.in | Não | Não publicado | Global; `current_condition` | WWO | Sem ToS de dados claro | Sim; comunitário |
| OpenWeatherMap | Sim | 60/min, 1 mi/mês; One Call 1 mil/dia | Global; atual | `weather[0].id` + `icon` | ODbL; comercial; atribuição + logo | Sim; 99,9% Enterprise |
| WeatherAPI | Sim | 100 mil/mês; 10 req/s; uptime 95,5% | Global; atual | `condition.code` + `icon` | Comercial; atribuição; cache atual ≤60 min | Sim; SLA pago |
| Visual Crossing | Não | Fair use, sem número | Global; `currentConditions` via `/today` | `icon` texto | Comercial; atribuição; distribuído exige backend/aprovação | Sim; sem SLA grátis |
| Tomorrow.io | Sim | 500/dia; 25/h; 3/s | Global; `realtime` | `weatherCode` próprio | 5 dias; comercial sob contato | Sim; SLA enterprise |
| Pirate Weather | Sim | 10 mil/mês | Global; `currently` | ícone Dark Sky | Comercial; crédito às fontes pedido | Sim; sem SLA grátis |
| Bright Sky | Não | Não publicado | Alemanha; `current_weather` | `icon` DWD | Termos DWD; todos os fins | Sim; sem SLA |
| NWS | Não; UA | Não publicado | EUA; previsão/observação | texto/ícones | Domínio público | Sim; oficial |

**Open-Meteo.** `[FATO]` `https://api.open-meteo.com/v1/forecast?latitude=...&longitude=...&current=temperature_2m,apparent_temperature,is_day,precipitation,weather_code,cloud_cover&timezone=auto`; °C é padrão. O teste retornou `current.interval=900`, `timezone=America/Sao_Paulo`, 23,2 °C e WMO 53. `current` usa modelo em passo de 15 min, não estação; modelos rodam a cada 1–6 h. Com `timeformat=iso8601`, o offset é congelado e DST no intervalo é ignorado; usar `timeformat=unixtime` + IANA. O grátis é só não comercial, com atribuição CC BY 4.0; logs podem guardar IP e coordenadas por 90 dias. Comercial: `customer-api.open-meteo.com` + `apikey`, meta de 99,9%. `[REC]` Primária para app não comercial; comercial usar plano pago ou MET Norway.

**MET Norway Locationforecast 2.0.** `[FATO]` `https://api.met.no/weatherapi/locationforecast/2.0/compact?lat=...&lon=...` cobre qualquer coordenada por até 9 dias (`air_temperature` °C, `symbol_code`). Fora dos Nórdicos atualiza a cada 6 h e proíbe repetir a mesma consulta por 3 h (30 min nos Nórdicos). Exige User-Agent com nome, versão e contato; genérico ou ausente recebe 403. Máximo 4 casas decimais; HTTPS, gzip e `If-Modified-Since`; status 203 indica depreciação. Sem SLA; comercial permitido; logs guardam IP e coordenadas; o ToS recomenda proxy. Em São Paulo, retornou 23,5 °C. `[REC]` Primária comercial sem chave ou fallback global; normalizar `symbol_code`.

**wttr.in.** `[FATO]` `https://wttr.in/{local}?format=j1` traz `temp_C`, `weatherCode` WWO e `weatherDesc`. Não publica limite, SLA nem termos de dados; o mantenedor já citou ~10 req/s informalmente e quedas por capacidade (issue #522). `[REC]` Fora da produção; no máximo diagnóstico.

**Provedores com chave.** `[FATO]` OWM Free: atual, previsão 5 dias e geocoding, 60/min e 1 mi/mês; One Call 4.0: 1 mil/dia, mas exige cartão e assinatura (limite padrão 2 mil/dia). WeatherAPI: 100 mil/mês, 10 req/s, 3 dias, atribuição e cache de atual ≤60 min. Visual Crossing: comercial sem chave, porém apps distribuídos não podem consultar anonimamente por instalação; exigem backend ou aprovação escrita, inclusive open source não comercial. No teste, `include=current` sem data retornou só `days`; `currentConditions` só veio com `/today?include=current`. `[REC]` OWM, WeatherAPI e Pirate Weather só como BYOK opcional no Gerenciador de Credenciais; nunca chave embutida. Visual Crossing fora do padrão distribuído.

**Regionais.** `[FATO]` Bright Sky é gratuito para todos os fins e só cobre a Alemanha (Paris: 404). NWS é domínio público, exige User-Agent e só cobre EUA (São Paulo: 404). `[REC]` Nenhum na cadeia global; Bright Sky pode ser plugin opcional na Alemanha.

## 2. Geolocalização automática sem chave

| Provedor de IP | Chave | Limite grátis | HTTPS grátis | Comercial/termos | Observação |
|---|---|---|---|---|---|
| ipwho.is | Não | 1.000/dia por IP cliente | Sim | Sim; sem SLA; "as is" | Cidade, região, coords, timezone; grátis sem atribuição explícita |
| ipdata.free | Não | 1.000/dia de cidade; depois só país/ASN | Sim | Sim, com atribuição "IP geolocation by ipdata.co" | Headers `RateLimit-*`; FAQ diz que não registra consultas |
| freeipapi.com | Não | 60/min (10 req/10 s) | Sim (TLS) | Sim | Servidores grátis só na Europa; precisão de cidade pior |
| ipapi.co | Não (trial) | ~100/dia; "não para produção" | Sim | Uso interno; dados efêmeros, máx. 24 h | Logs de IP; data broker; não recomendado |
| ip-api.com | Não | 45/min | **Não** no grátis | **Não** comercial no grátis | Inviável para app privado e comercial |
| ipinfo.io | Token | Lite só país; cidade no Core pago (US$ 26/mês) | Sim | Comercial no Core | Grátis não serve para cidade |
| ipregistry / ipapi.is | Sim | 20 mil créditos únicos / 1.000/dia com conta | Sim | Pagos/comerciais | Não são keyless contínuos; `ipapi.is` sem chave só dá 11 campos |

`[FATO]` No teste ao vivo, ipwho.is e ipdata.free localizaram Belo Horizonte (MG); freeipapi retornou Caeté (MG), a ~40 km, para a mesma saída de rede. IP indica o ponto de saída (VPN, operadora ou datacenter podem distorcer), costuma apontar o centro da cidade e não identifica residência; consultas sem chave enviam o IP público ao provedor. `[REC]` Sequência: `ipwho.is` → `ipdata.free` → `freeipapi.com`; exibir atribuição do ipdata quando usada. Arredondar coordenadas para 2 casas (~1,1 km), não persistir o IP e reconsultar a cada 24 h ou em troca de rede. Evitar ipapi.co e ip-api.com.

**Windows Location Services.** `[FATO]` `Geolocator` funciona em UWP, WinUI 3 empacotado e desktop desempacotado. Empacotado declara `<DeviceCapability Name="location"/>`; desempacotado não precisa de manifesto, mas precisa de `RequestAccessAsync` em primeiro plano, na thread de UI. O prompt aparece uma vez por app; depois valem `Serviços de localização` e `Permitir que aplicativos da área de trabalho acessem sua localização`. Apps desktop não têm controle preciso por app; políticas empresariais (Windows 11 24H2+) podem negar apps sem assinatura. O Windows combina GPS, Wi-Fi, torres celulares, IP e local padrão; em desktop sem Wi-Fi, sobra IP ou local padrão. Com localização ligada, envia pontos de acesso, torres e IP à Microsoft e a parceiros (HERE, Skyhook), de forma desidentificada. `[REC]` Opção explícita ("Usar localização do Windows"), nunca padrão silencioso. Consulta única (`GetGeopositionAsync`, 5–10 km), sem `PositionChanged`; em `Denied`, link para `ms-settings:privacy-location` e fallback IP/manual. Fuso horário não serve como proxy de localização.

## 3. Geocodificação para localização manual

`[FATO]` Open-Meteo Geocoding (`https://geocoding-api.open-meteo.com/v1/search?name=...&count=5&language=pt&format=json`) é keyless, aceita `count` até 100, busca por prefixo a partir de 3 caracteres e retorna `latitude`, `longitude`, `timezone`, `country_code`, `admin1` e população. O teste com `name=São Paulo&language=pt` retornou "São Paulo", "Brasil" e `America/Sao_Paulo`. Uso comercial exige chave/plano; atribuição à GeoNames. `[REC]` É o provedor primário: debounce de 400–600 ms, mínimo 3 caracteres, filtro por país quando houver ambiguidade, cache local das buscas e envio de `latitude/longitude` do item escolhido.

`[FATO]` Nominatim público limita a 1 req/s por aplicação, exige User-Agent ou Referer identificável, atribuição ODbL, cache e proíbe autocomplete; consultas periódicas de apps são tratadas como geocodificação em massa. Photon é aberto, mas a instância pública pede uso justo e pode limitar. `[REC]` Nominatim só como fallback em envio explícito de busca sem resultado no Open-Meteo, nunca enquanto o usuário digita. Photon não é necessário.

## 4. Mapeamento WMO para ícones e rótulos pt-BR

`[FATO]` Open-Meteo retorna apenas o número WMO; os 29 códigos documentados estão abaixo. `[REC]` Normalizar tudo para um enum interno e escolher variante dia/noite com `is_day`.

| Código | Rótulo pt-BR | Ícone interno |
|---|---|---|
| 0 | Céu limpo | sol / lua |
| 1 | Predominantemente limpo | sol / lua |
| 2 | Parcialmente nublado | sol entre nuvens / lua entre nuvens |
| 3 | Nublado | nuvem |
| 45, 48 | Nevoeiro; nevoeiro com geada | nevoeiro |
| 51, 53, 55 | Garoa fraca, moderada, forte | garoa |
| 56, 57 | Garoa congelante fraca, forte | chuva congelante |
| 61, 63, 65 | Chuva fraca, moderada, forte | chuva |
| 66, 67 | Chuva congelante fraca, forte | chuva congelante |
| 71, 73, 75 | Neve fraca, moderada, forte | neve |
| 77 | Grãos de neve | neve |
| 80, 81, 82 | Pancadas de chuva fracas, moderadas, fortes | pancada de chuva |
| 85, 86 | Pancadas de neve fracas, fortes | pancada de neve |
| 95, 97 | Tempestade; tempestade forte | tempestade |
| 96, 99 | Tempestade com granizo fraco, forte | tempestade com granizo |

`[REC]` Código desconhecido: ícone de nuvem e rótulo "Condição não identificada". Exibir °C com arredondamento consistente (`23 °C` na UI, ou uma casa se desejado), hora local formatada com o IANA do provedor e "Atualizado às HH:mm". Fundir os códigos WWO do wttr.in, `symbol_code` do MET e condition IDs de outros provedores para o mesmo enum.

## 5. Estratégia operacional

- **Licença primeiro.** `[REC]` Não comercial: Open-Meteo primário, MET fallback. Comercial: MET primário (ou Open-Meteo pago). Sem backend, não usar Visual Crossing distribuído.
- **Cache.** `[REC]` Guardar só o snapshot normalizado (temperatura, sensação, código, ícone, `is_day`, hora local, fuso, `fetched_at`, provedor, validade), não o JSON bruto. Chave: coordenadas arredondadas (2 casas) + provedor. TTL 30 min; "desatualizado" >2 h; "muito antigo" >24 h. Respeitar mínimos do provedor (MET: 30 min/3 h).
- **Atualização.** `[REC]` App visível: 30 min (mínimo 15). Segundo plano: 60 min ou só ao abrir/retomar. Manual: 1 a cada 5 min. Jitter para evitar sincronização; não buscar ao redesenhar a UI. O `current` muda a cada 15 min, mas os modelos rodam a cada 1–6 h.
- **Rede e falhas.** `[REC]` Conexão 3 s, total 8 s, no máximo 1 retry; fallback em série, sem fan-out paralelo. Backoff: 1, 2, 5, 15, 30 e 60 min, jitter ±20%; respeitar `Retry-After`, `RateLimit-Reset`, `X-Ttl` e `Expires`. Após 3 falhas, circuito aberto por 30 min e servir cache; 429 não retenta na hora.
- **Offline e dados velhos.** `[REC]` Renderizar cache na hora; se online e expirado, atualizar em segundo plano. Sem cache: "Clima indisponível sem conexão. Toque para definir sua cidade." Mostrar "Atualizado há X min/h"; >2 h, selo "Desatualizado". Nunca exibir dado velho como atual.
- **Privacidade.** `[REC]` Primeira execução: "Detectar por IP" (aviso: IP e coordenadas vão aos provedores), "Usar localização do Windows" (aviso Microsoft/HERE/Skyhook e permissão) e "Escolher cidade". Só chamar IP após escolha explícita. Não logar IP nem coordenadas exatas; logar provedor, status, latência e coordenadas arredondadas. Sem analytics; TLS; opção de limpar localização/cache.
- **Armazenamento.** `[REC]` Em `%APPDATA%\<App>\`, `settings.json` e `weather-cache.json`, escrita atômica e schema versionado. Localização: `{mode, name, admin1, country_code, lat, lon, timezone, source, saved_at}`. Manual até 4 casas; IP/Windows 2 casas. Sem IP salvo. IP expira em 24 h ou troca de rede; Windows é reconsultado ao abrir; o snapshot serve de cache offline.
- **Atribuição.** `[REC]` Provedor ativo perto do clima, com link: "Weather data by Open-Meteo.com", "Data from MET Norway" ou, se usado, "IP geolocation by ipdata.co". No fallback, trocar atribuição e origem.

## 6. Arquitetura de provedores e sequência

`[REC]` Três traits assíncronos, com erros tipados (`Timeout`, `RateLimited`, `Denied`, `Unavailable`, `InvalidResponse`):

- `WeatherProvider`: `id()`, `attribution()`, `min_cache_ttl()`, `fetch_current(&Point) -> Result<WeatherNow, ProviderError>`. Cada adaptador converte sua resposta para `WeatherNow` (equivalente a `NormalizedWeather`).
- `GeolocationProvider`: `id()`, `needs_consent()`, `locate(&CancelToken) -> Result<ApproxLocation, GeoError>`. `ApproxLocation` carrega `lat/lon`, cidade, região, país, fuso, origem (`Ip`, `Windows`, `Manual`) e precisão estimada.
- `GeocodingProvider`: `id()`, `search(query, locale) -> Result<Vec<Place>, GeoError>`; `Place` carrega id estável, nome, região, país, lat/lon e fuso.

Serviços orquestradores: `LocationService` (IP, Windows ou manual), `WeatherService` (cache, cadeia, backoff) e `PlaceSearchService` (geocoding com cache). A UI consome só estados normalizados.

Sequência de chamadas:

1. Carregar configurações, localização e snapshot; se houver snapshot da localização atual, exibir já com a idade.
2. Manual: usar o local salvo. IP: reutilizar localização com menos de 24 h e mesma rede; senão ipwho.is → ipdata.free → freeipapi, arredondar e salvar. Windows: só após clique, `RequestAccessAsync` na thread de UI e `GetGeopositionAsync`; se negado, oferecer IP ou manual.
3. Se o snapshot expirou e há rede, chamar o provedor primário; validar faixas e código; normalizar, salvar e atualizar a UI.
4. Em erro, timeout ou 429, respeitar a espera e chamar o fallback uma vez. Se ambos falharem, manter cache, marcar "desatualizado" e agendar retry com backoff.
5. Na busca manual, Open-Meteo Geocoding após debounce; Nominatim só em envio explícito sem resultados, a 1 req/s.

## 7. Riscos e mitigações

| Risco | Mitigação |
|---|---|
| Open-Meteo grátis em app comercial | Gate de licença; MET Norway ou plano pago |
| Chave extraída do `.exe` | BYOK no Credential Manager ou keyless; nunca embutir |
| Visual Crossing anônimo distribuído; wttr.in instável | Fora da cadeia; só com backend/aprovação ou diagnóstico |
| IP errado (VPN/cidade vizinha) | Rótulo "aproximado", troca fácil, opção Windows |
| Windows nega ou envia dados à nuvem | Opt-in, consulta única, fallback IP/manual, aviso |
| DST/fuso errados | `unixtime` + IANA ou timestamp local; testar virada |
| Schema/URL mudam | Adaptadores isolados, validação, testes de contrato |
| 429/rajadas | Cache, jitter, backoff, circuit breaker, sem paralelo |
| Dado velho como atual | Idade visível e estados fresco/desatualizado/antigo |
| Nominatim bloqueado | Sem autocomplete, 1 req/s, cache, só fallback |

## 8. Fronteira entre fato e recomendação

`[FATO]` Limites, licenças e restrições citados são publicados pelos provedores; os testes de 27/12/2026 confirmaram disponibilidade, cobertura regional e divergência entre serviços de IP. `[REC]` A arquitetura da seção 6 é uma escolha de engenharia e cumprimento de licenças, não garantia de exatidão ou disponibilidade futura.

## 9. Fontes (acesso em 27/12/2026)

- Open-Meteo: https://open-meteo.com/en/docs ; https://open-meteo.com/en/terms ; https://open-meteo.com/en/pricing ; https://open-meteo.com/en/licence ; https://open-meteo.com/en/docs/geocoding-api ; https://github.com/open-meteo/geocoding-api
- MET Norway: https://api.met.no/weatherapi/locationforecast/2.0/documentation ; https://docs.api.met.no/doc/TermsOfService ; https://docs.api.met.no/doc/License ; https://docs.api.met.no/doc/FAQ
- wttr.in: https://raw.githubusercontent.com/chubin/wttr.in/master/README.md ; https://wttr.in/:help ; https://github.com/chubin/wttr.in/issues/522
- OpenWeatherMap: https://openweathermap.org/price ; https://openweathermap.org/llms-full.txt ; https://openweathermap.org/faq.md
- WeatherAPI.com: https://www.weatherapi.com/pricing.aspx ; https://www.weatherapi.com/terms.aspx ; https://www.weatherapi.com/docs/realtime-api/
- Visual Crossing: https://www.visualcrossing.com/resources/documentation/weather-api/free-weather-api-no-key/ ; https://www.visualcrossing.com/weather-service-terms/
- Tomorrow.io: https://support.tomorrow.io/hc/en-us/articles/20273728362644-Free-API-Plan-Rate-Limits ; https://www.tomorrow.io/weather-api/
- Pirate Weather: https://pirateweather.net/ ; https://docs.pirateweather.net/en/latest/API/ ; https://docs.pirateweather.net/en/latest/API/data-blocks/
- Bright Sky e NWS: https://brightsky.dev/ ; https://www.weather.gov/documentation/services-web-api ; https://www.weather.gov/disclaimer
- IP: https://ipwhois.io/documentation ; https://ipwhois.io/terms ; https://ipwhois.io/privacy ; https://ipdata.co/free ; https://ipdata.co/pricing.html ; https://freeipapi.com/ ; https://freeipapi.com/terms ; https://ipapi.co/ ; https://ipapi.co/terms/ ; https://ipapi.co/privacy/ ; https://ip-api.com/docs/api:json ; https://ipinfo.io/pricing ; https://ipregistry.co/pricing ; https://ipapi.is/
- Windows: https://learn.microsoft.com/en-us/windows/apps/develop/maps-and-location/get-location ; https://learn.microsoft.com/en-us/uwp/api/windows.devices.geolocation.geolocator.requestaccessasync?view=winrt-28000 ; https://learn.microsoft.com/en-us/uwp/api/windows.devices.geolocation.geolocator?view=winrt-28000 ; https://support.microsoft.com/en-us/windows/privacy/windows-location-service-and-privacy ; https://learn.microsoft.com/en-us/windows/win32/nativewifi/wi-fi-access-location-changes ; https://learn.microsoft.com/en-us/windows/client-management/manage-desktop-app-privacy-access
- Geocoding: https://operations.osmfoundation.org/policies/nominatim/ ; https://nominatim.org/release-docs/latest/api/Search/ ; https://photon.komoot.io/
- Testes ao vivo: chamadas GET diretas aos endpoints citados em 27/12/2026.
